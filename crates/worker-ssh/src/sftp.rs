//! Dauerhafte SFTP-Sitzung für die Dateitransfer-Karte: Verzeichnisse, Anlegen, Umbenennen, Löschen, Rechte,
//! Zeitstempel, Holen und Ablegen mit Fortsetzen, Fortschritt und Abbruch. Läuft über das Subsystem `sftp` einer
//! bestehenden SSH-Verbindung (keine Shell).

use russh_sftp::client::SftpSession;
use russh_sftp::protocol::{FileAttributes, OpenFlags};
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};

use crate::client::{SshConnection, SshError};

/// Eintrag einer Verzeichnisliste.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SftpItem {
    pub name: String,
    pub dir: bool,
    /// Symbolische Verknüpfung (`dir` sagt dann, ob das Ziel ein Verzeichnis ist).
    pub link: bool,
    pub size: u64,
    pub mtime: u64,
    pub perms: Option<u32>,
    pub owner: String,
    pub group: String,
}

/// Ergebnis eines Abbruchs über den Fortschrittsrückruf.
pub const CANCELLED: &str = "abgebrochen";

fn err(what: &str, e: impl std::fmt::Display) -> SshError {
    SshError::Sftp(format!("{what}: {e}"))
}

/// Offene SFTP-Sitzung.
pub struct SftpFiles {
    s: SftpSession,
}

impl SshConnection {
    /// SFTP-Sitzung für mehrere Dateioperationen.
    pub async fn sftp_files(&self) -> Result<SftpFiles, SshError> {
        Ok(SftpFiles { s: self.sftp_open().await? })
    }
}

fn item(name: String, m: &FileAttributes) -> SftpItem {
    SftpItem {
        name,
        dir: m.is_dir(),
        link: m.is_symlink(),
        size: m.size.unwrap_or(0),
        mtime: m.mtime.map(u64::from).unwrap_or(0),
        perms: m.permissions.map(|p| p & 0o7777),
        owner: m.user.clone().or_else(|| m.uid.map(|u| u.to_string())).unwrap_or_default(),
        group: m.group.clone().or_else(|| m.gid.map(|g| g.to_string())).unwrap_or_default(),
    }
}

fn join(dir: &str, name: &str) -> String {
    if dir.ends_with('/') {
        format!("{dir}{name}")
    } else {
        format!("{dir}/{name}")
    }
}

impl SftpFiles {
    /// Startverzeichnis (absolut).
    pub async fn home(&self) -> Result<String, SshError> {
        self.s.canonicalize(".").await.map_err(|e| err(".", e))
    }

    /// Absoluter Pfad (Verknüpfungen aufgelöst).
    pub async fn canonicalize(&self, path: &str) -> Result<String, SshError> {
        self.s.canonicalize(path).await.map_err(|e| err(path, e))
    }

    /// Verzeichnis lesen (ohne `.` und `..`): Verzeichnisse zuerst, dann nach Namen. Bei Verknüpfungen zeigt `dir`,
    /// ob das Ziel ein Verzeichnis ist.
    pub async fn list(&self, dir: &str) -> Result<Vec<SftpItem>, SshError> {
        let rd = self.s.read_dir(dir).await.map_err(|e| err(dir, e))?;
        let mut out = Vec::new();
        for e in rd {
            let name = e.file_name();
            let m = e.metadata();
            let mut it = item(name.clone(), &m);
            if it.link {
                if let Ok(t) = self.s.metadata(join(dir, &name)).await {
                    it.dir = t.is_dir();
                }
            }
            out.push(it);
        }
        out.sort_by(|a, b| b.dir.cmp(&a.dir).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
        Ok(out)
    }

    /// Eintrag zu einem Pfad (ohne Verknüpfungen zu folgen); `None`, wenn er fehlt.
    pub async fn stat(&self, path: &str) -> Result<Option<SftpItem>, SshError> {
        match self.s.symlink_metadata(path).await {
            Ok(m) => {
                let name = path.trim_end_matches('/').rsplit('/').next().unwrap_or(path).to_string();
                let mut it = item(name, &m);
                if it.link {
                    if let Ok(t) = self.s.metadata(path).await {
                        it.dir = t.is_dir();
                    }
                }
                Ok(Some(it))
            }
            Err(russh_sftp::client::error::Error::Status(s)) if s.status_code == russh_sftp::protocol::StatusCode::NoSuchFile => Ok(None),
            Err(e) => Err(err(path, e)),
        }
    }

    pub async fn mkdir(&self, path: &str) -> Result<(), SshError> {
        self.s.create_dir(path).await.map_err(|e| err(path, e))
    }

    pub async fn rmdir(&self, path: &str) -> Result<(), SshError> {
        self.s.remove_dir(path).await.map_err(|e| err(path, e))
    }

    pub async fn remove(&self, path: &str) -> Result<(), SshError> {
        self.s.remove_file(path).await.map_err(|e| err(path, e))
    }

    pub async fn rename(&self, from: &str, to: &str) -> Result<(), SshError> {
        self.s.rename(from, to).await.map_err(|e| err(from, e))
    }

    /// Rechte setzen (setstat, nur die Rechtebits).
    pub async fn chmod(&self, path: &str, mode: u32) -> Result<(), SshError> {
        let a = FileAttributes { permissions: Some(mode & 0o7777), ..FileAttributes::empty() };
        self.s.set_metadata(path, a).await.map_err(|e| err(path, e))
    }

    /// Änderungs- und Zugriffszeit setzen.
    pub async fn set_mtime(&self, path: &str, mtime: u64) -> Result<(), SshError> {
        let t = u32::try_from(mtime).unwrap_or(u32::MAX);
        let a = FileAttributes { atime: Some(t), mtime: Some(t), ..FileAttributes::empty() };
        self.s.set_metadata(path, a).await.map_err(|e| err(path, e))
    }

    /// Leere Datei anlegen (vorhandene bleibt unverändert).
    pub async fn create_empty(&self, path: &str) -> Result<(), SshError> {
        let f = self.s.open_with_flags(path, OpenFlags::WRITE | OpenFlags::CREATE).await.map_err(|e| err(path, e))?;
        f.close().await.map_err(|e| err(path, e))
    }

    /// Datei holen ab `offset` (0 = ganz, sonst wird an die lokale Datei angehängt). `progress` bekommt die
    /// übertragenen Bytes dieses Aufrufs; `false` bricht ab (Fehler [`CANCELLED`]).
    pub async fn get(&self, remote: &str, local: &std::path::Path, offset: u64, progress: &mut (dyn FnMut(u64) -> bool + Send)) -> Result<u64, SshError> {
        let mut src = self.s.open(remote).await.map_err(|e| err(remote, e))?;
        if offset > 0 {
            src.seek(std::io::SeekFrom::Start(offset)).await.map_err(|e| err(remote, e))?;
        }
        let mut dst = if offset > 0 {
            tokio::fs::OpenOptions::new().append(true).open(local).await
        } else {
            tokio::fs::File::create(local).await
        }
        .map_err(|e| err(&local.display().to_string(), e))?;
        let mut buf = vec![0u8; 64 * 1024];
        let mut n = 0u64;
        loop {
            let k = src.read(&mut buf).await.map_err(|e| err(remote, e))?;
            if k == 0 {
                break;
            }
            dst.write_all(&buf[..k]).await.map_err(|e| err(&local.display().to_string(), e))?;
            n += k as u64;
            if !progress(n) {
                let _ = dst.flush().await;
                let _ = src.close().await;
                return Err(SshError::Sftp(CANCELLED.into()));
            }
        }
        dst.flush().await.map_err(|e| err(&local.display().to_string(), e))?;
        let _ = src.close().await;
        Ok(n)
    }

    /// Datei ablegen ab `offset` (0 = neu bzw. überschreiben; sonst ab dieser Stelle weiterschreiben).
    pub async fn put(&self, local: &std::path::Path, remote: &str, offset: u64, progress: &mut (dyn FnMut(u64) -> bool + Send)) -> Result<u64, SshError> {
        let mut src = tokio::fs::File::open(local).await.map_err(|e| err(&local.display().to_string(), e))?;
        let flags = if offset > 0 { OpenFlags::WRITE | OpenFlags::CREATE } else { OpenFlags::WRITE | OpenFlags::CREATE | OpenFlags::TRUNCATE };
        let mut dst = self.s.open_with_flags(remote, flags).await.map_err(|e| err(remote, e))?;
        if offset > 0 {
            src.seek(std::io::SeekFrom::Start(offset)).await.map_err(|e| err(&local.display().to_string(), e))?;
            dst.seek(std::io::SeekFrom::Start(offset)).await.map_err(|e| err(remote, e))?;
        }
        let mut buf = vec![0u8; 64 * 1024];
        let mut n = 0u64;
        loop {
            let k = src.read(&mut buf).await.map_err(|e| err(&local.display().to_string(), e))?;
            if k == 0 {
                break;
            }
            dst.write_all(&buf[..k]).await.map_err(|e| err(remote, e))?;
            n += k as u64;
            if !progress(n) {
                let _ = dst.shutdown().await;
                let _ = dst.close().await;
                return Err(SshError::Sftp(CANCELLED.into()));
            }
        }
        dst.shutdown().await.map_err(|e| err(remote, e))?;
        let _ = dst.close().await;
        Ok(n)
    }

    /// Kurze Anfrage, die die Verbindung wach hält.
    pub async fn keepalive(&self) -> Result<(), SshError> {
        self.s.canonicalize(".").await.map(|_| ()).map_err(|e| err(".", e))
    }

    pub async fn close(&self) {
        let _ = self.s.close().await;
    }
}
