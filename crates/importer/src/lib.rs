//! Import aus Remote Desktop Manager (`.rdm` XML, JSON-Export, `.csv`) und Royal TS
//! (`.rtsz` ZIP mit JSON, `.rtsx` XML).
//!
//! Ablauf: Lesen in ein Zwischenmodell → Plan mit Vorschau und Bericht →
//! Übernahme in Index und KDBX. Kennwörter wandern nur in die KDBX.

pub mod csv;
pub mod export;
pub mod plan;
pub mod rdm;
pub mod royal;
pub mod xml;

use rj_core::{Protocol, Secret};

/// Dateitransfer-Typen anderer Programme (FTP, FTPS, SFTP, SCP …): Optionen mit dem passenden
/// Protokoll, sonst `None`. SCP-Verbindungen laufen bei uns über SFTP.
pub(crate) fn files_kind(kind: &str) -> Option<rj_core::FilesOptions> {
    let k = kind.trim().to_ascii_lowercase();
    let mut o = rj_core::FilesOptions::default();
    if k.contains("sftp") || k.contains("scp") {
        o.scheme = rj_core::FilesScheme::Sftp;
    } else if k.contains("ftps") {
        o.scheme = rj_core::FilesScheme::Ftp;
        o.encryption = rj_core::FtpEncryption::TlsRequired;
    } else if k.contains("ftp") || k.contains("filetransfer") {
        o.scheme = if k.contains("filetransfer") { rj_core::FilesScheme::Sftp } else { rj_core::FilesScheme::Ftp };
    } else {
        return None;
    }
    Some(o)
}

/// Optionen einer importierten Verbindung: bei Dateitransfer aus dem Typnamen der Quelle.
pub(crate) fn source_options(p: Protocol, kind: &str) -> Option<rj_core::ProtocolOptions> {
    (p == Protocol::Files).then(|| rj_core::ProtocolOptions::Files(files_kind(kind).unwrap_or_default()))
}

#[derive(Debug, thiserror::Error)]
pub enum ImportError {
    #[error("Datei: {0}")]
    Io(#[from] std::io::Error),
    #[error("Zeichensatz: {0}")]
    Encoding(String),
    #[error("Format: {0}")]
    Format(String),
    #[error("Die Datei ist mit einem Kennwort geschützt (verschlüsseltes ZIP).")]
    PasswordNeeded,
    #[error("Das Kennwort für das ZIP stimmt nicht.")]
    PasswordWrong,
}

/// Zugangsdaten aus der Quelle.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SourceCredential {
    pub username: String,
    pub domain: Option<String>,
    pub password: Option<Secret>,
}

/// Eintrag aus der Quelle (Ordner oder Verbindung).
#[derive(Debug, Clone, PartialEq)]
pub enum SourceItem {
    Folder {
        id: String,
        parent: Option<String>,
        name: String,
        order: i64,
    },
    Connection {
        id: String,
        parent: Option<String>,
        name: String,
        order: i64,
        protocol: Protocol,
        host: String,
        port: Option<u16>,
        /// Eigene Zugangsdaten der Verbindung.
        credential: Option<SourceCredential>,
        /// Verweis auf einen Zugangsdatensatz der Quelle.
        credential_ref: Option<String>,
        /// Protokolloptionen, wenn die Quelle sie mitbringt (remotejoe-Export).
        options: Option<rj_core::ProtocolOptions>,
    },
    /// Eigenständiger Zugangsdatensatz der Quelle.
    Credential { id: String, name: String, credential: SourceCredential },
}

/// Ergebnis des Lesens: Einträge in Quellreihenfolge und Beobachtungen.
#[derive(Debug, Clone, Default)]
pub struct SourceDocument {
    pub format: String,
    pub items: Vec<SourceItem>,
    /// Übersprungene Einträge (Name, Grund).
    pub skipped: Vec<(String, String)>,
    /// Unbekannte Felder (Feldname, Anzahl).
    pub unknown_fields: Vec<(String, usize)>,
    pub warnings: Vec<String>,
    /// Einträge, deren Kennwort verschlüsselt exportiert wurde und nicht übernommen werden kann.
    pub encrypted_passwords: usize,
    /// Dieselben Einträge mit Art (`target` oder `credential`) und Name.
    pub encrypted_entries: Vec<(String, String)>,
}

impl SourceDocument {
    pub(crate) fn note_unknown(&mut self, field: &str) {
        match self.unknown_fields.iter_mut().find(|(f, _)| f == field) {
            Some(e) => e.1 += 1,
            None => self.unknown_fields.push((field.to_string(), 1)),
        }
    }
}

/// Größte zulässige Quelldatei bzw. entpackte Archivdatei.
pub const MAX_FILE: u64 = 64 * 1024 * 1024;
/// Größte Verschachtelungstiefe von Ordnern beim Import.
pub const MAX_DEPTH: usize = 64;

/// Liest eine Datei nach Endung.
pub fn read_file(path: &std::path::Path) -> Result<SourceDocument, ImportError> {
    read_file_with_password(path, None)
}

/// Wie `read_file`; `password` entschlüsselt ein ZIP mit AES (remotejoe-Export).
pub fn read_file_with_password(path: &std::path::Path, password: Option<&str>) -> Result<SourceDocument, ImportError> {
    use std::io::Read;
    let mut bytes = Vec::new();
    std::fs::File::open(path)?.take(MAX_FILE + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_FILE {
        return Err(ImportError::Format(format!("Datei ist größer als {} MiB", MAX_FILE >> 20)));
    }
    let name = path.display().to_string();
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "rtsz" => royal::read_rtsz(&bytes),
        "rtsx" => royal::read_rtsx(text(&bytes, &name)?),
        "csv" => csv::read_csv(text(&bytes, &name)?),
        "zip" => export::read_zip(&bytes, password),
        "json" => {
            let t = text(&bytes, &name)?;
            if export::is_export(t) {
                export::read_json(t)
            } else {
                rdm::read_json(t)
            }
        }
        _ => rdm::read_xml(text(&bytes, &name)?),
    }
}

pub(crate) fn text<'a>(bytes: &'a [u8], name: &str) -> Result<&'a str, ImportError> {
    let b = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    rj_core::charset::validate_utf8(b, name).map_err(|e| ImportError::Encoding(e.to_string()))
}
