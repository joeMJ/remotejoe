//! Angenommene Host keys und Zertifikate ([`crate::model::TrustEntry`]).
//!
//! Sie liegen im Index und damit in der Schlüsseldatenbank. Alle Prüfungen fragen den Zwischenstand [`TrustStore`]: im
//! Hauptprogramm gefüllt aus dem Index, in einem Hilfsprozess aus den Angaben des Verbindungsauftrags. Neues sammelt der
//! Zwischenstand; das Hauptprogramm übernimmt es in den Index, ein Hilfsprozess meldet es dorthin.

use std::sync::{Arc, Mutex};

use uuid::Uuid;

use crate::model::{TrustEntry, TrustKind};

/// Schlüsselart eines Zertifikats.
pub const X509: &str = "X.509";

impl TrustEntry {
    pub fn new(kind: TrustKind, host: &str, port: u16, algorithm: &str, fingerprint: &str) -> TrustEntry {
        TrustEntry {
            id: Uuid::new_v4(),
            kind,
            host: host.to_string(),
            port,
            algorithm: algorithm.to_string(),
            fingerprint: fingerprint.to_string(),
            fingerprint_md5: String::new(),
            data: String::new(),
            accepted: String::new(),
            manual: false,
            target: None,
        }
    }

    /// Dieselbe Stelle (Art, Rechner, Port, Schlüsselart, Ziel): Ein neuer Eintrag ersetzt den alten. In der Liste
    /// erlaubter Host keys stehen dagegen mehrere je Rechner.
    pub fn same_place(&self, o: &TrustEntry) -> bool {
        if self.kind != o.kind {
            return false;
        }
        if self.kind == TrustKind::Allowed {
            return self.id == o.id;
        }
        self.port == o.port && self.host.eq_ignore_ascii_case(&o.host) && self.algorithm == o.algorithm && self.target == o.target
    }

    /// Derselbe Inhalt, ohne Kennung, Datum und Herkunft.
    pub fn same_key(&self, o: &TrustEntry) -> bool {
        self.fingerprint == o.fingerprint && self.data == o.data
    }
}

/// Einträge in eine Liste übernehmen (gleiche Stelle ersetzt, die Kennung bleibt). Zahl der Änderungen.
pub fn put(list: &mut Vec<TrustEntry>, new: Vec<TrustEntry>) -> usize {
    let mut n = 0;
    for mut e in new {
        match list.iter_mut().find(|x| x.same_place(&e)) {
            Some(x) if *x == e || (x.kind != TrustKind::Allowed && x.same_key(&e)) => continue,
            Some(x) => {
                e.id = x.id;
                *x = e;
            }
            None => list.push(e),
        }
        n += 1;
    }
    n
}

/// Zwei Fassungen der Liste zusammenführen, die beide von `base` abstammen: `theirs` und darauf die eigenen Änderungen.
/// Haben beide dieselbe Stelle geändert, gilt der später angenommene Eintrag.
pub fn merge(base: &[TrustEntry], mine: &[TrustEntry], theirs: &[TrustEntry]) -> Vec<TrustEntry> {
    let find = |l: &[TrustEntry], e: &TrustEntry| l.iter().find(|x| x.id == e.id || x.same_place(e)).cloned();
    // Von mir gelöscht – außer die andere Seite hat den Eintrag seither geändert.
    let mut out: Vec<TrustEntry> = theirs.iter().filter(|t| find(mine, t).is_some() || find(base, t).is_none_or(|b| b != **t)).cloned().collect();
    for m in mine {
        let before = find(base, m);
        if before.as_ref() == Some(m) {
            continue;
        }
        match out.iter().position(|x| x.id == m.id || x.same_place(m)) {
            Some(i) => {
                let theirs_changed = before.as_ref() != Some(&out[i]);
                if !theirs_changed || m.accepted >= out[i].accepted {
                    out[i] = m.clone();
                }
            }
            None => out.push(m.clone()),
        }
    }
    out
}

type Hook = Arc<dyn Fn(&TrustEntry) + Send + Sync>;

#[derive(Default)]
struct Inner {
    entries: Vec<TrustEntry>,
    /// Angenommen, noch nicht im Index.
    added: Vec<TrustEntry>,
    /// Gespeichert wird nur bei offener, beschreibbarer Schlüsseldatenbank.
    writable: bool,
    /// Eine Zustimmung des Anwenders ließ sich nicht speichern (für den Hinweis der Oberfläche).
    once: bool,
    hook: Option<Hook>,
}

/// Zwischenstand der angenommenen Host keys und Zertifikate; Kopien teilen sich denselben Stand.
#[derive(Clone, Default)]
pub struct TrustStore(Arc<Mutex<Inner>>);

impl std::fmt::Debug for TrustStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "TrustStore({} Einträge)", self.lock().entries.len())
    }
}

impl TrustStore {
    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Beschreibbarer Stand aus Einträgen (Hilfsprozesse, Tests).
    pub fn with(entries: Vec<TrustEntry>) -> TrustStore {
        let s = TrustStore::default();
        s.load(entries, true);
        s
    }

    /// Jede Annahme zusätzlich melden (Hilfsprozess → Hauptprogramm).
    pub fn on_add(self, f: impl Fn(&TrustEntry) + Send + Sync + 'static) -> TrustStore {
        self.lock().hook = Some(Arc::new(f));
        self
    }

    /// Stand der Schlüsseldatenbank übernehmen. Noch nicht Übernommenes bleibt gültig.
    pub fn load(&self, entries: Vec<TrustEntry>, writable: bool) {
        let mut i = self.lock();
        i.entries = entries;
        let added = i.added.clone();
        put(&mut i.entries, added);
        i.writable = writable;
    }

    /// Beim Sperren: nichts bleibt im Speicher.
    pub fn clear(&self) {
        let mut i = self.lock();
        i.entries.clear();
        i.added.clear();
        i.writable = false;
    }

    pub fn writable(&self) -> bool {
        self.lock().writable
    }

    /// Der Anwender hat zugestimmt, gespeichert werden kann es nicht: Die Oberfläche weist einmal darauf hin.
    pub fn note_once(&self) {
        self.lock().once = true;
    }

    pub fn take_once(&self) -> bool {
        std::mem::take(&mut self.lock().once)
    }

    pub fn entries(&self) -> Vec<TrustEntry> {
        self.lock().entries.clone()
    }

    pub fn of(&self, kind: TrustKind) -> Vec<TrustEntry> {
        self.lock().entries.iter().filter(|e| e.kind == kind).cloned().collect()
    }

    /// Angenommener Fingerabdruck eines Zertifikats für Rechner und Port.
    pub fn certificate(&self, kind: TrustKind, host: &str, port: u16) -> Option<String> {
        self.lock().entries.iter().find(|e| e.kind == kind && e.port == port && e.target.is_none() && e.host.eq_ignore_ascii_case(host)).map(|e| e.fingerprint.clone())
    }

    /// Annehmen. `false`: Die Schlüsseldatenbank ist gesperrt oder nur lesbar, es wurde nichts gemerkt.
    pub fn accept(&self, new: Vec<TrustEntry>) -> bool {
        let hook = {
            let mut i = self.lock();
            if !i.writable {
                return false;
            }
            put(&mut i.entries, new.clone());
            put(&mut i.added, new.clone());
            i.hook.clone()
        };
        if let Some(h) = hook {
            new.iter().for_each(|e| h(e));
        }
        true
    }

    /// Zertifikat annehmen.
    pub fn accept_certificate(&self, kind: TrustKind, host: &str, port: u16, fingerprint: &str) -> bool {
        self.accept(vec![TrustEntry::new(kind, host, port, X509, fingerprint)])
    }

    /// Angenommenes, das noch in den Index gehört.
    pub fn take_added(&self) -> Vec<TrustEntry> {
        std::mem::take(&mut self.lock().added)
    }
}

/// `host:port` bzw. `[host]:port` zerlegen.
pub fn split_host_port(s: &str) -> Option<(String, u16)> {
    let (h, p) = s.trim().rsplit_once(':')?;
    let port = p.parse().ok()?;
    let h = h.trim_start_matches('[').trim_end_matches(']');
    (!h.is_empty()).then(|| (h.to_string(), port))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn e(host: &str, fp: &str, at: &str) -> TrustEntry {
        TrustEntry { accepted: at.into(), ..TrustEntry::new(TrustKind::Https, host, 443, X509, fp) }
    }

    #[test]
    fn same_place_is_replaced_and_keeps_its_id() {
        let a = e("192.0.2.1", "aa", "1");
        let mut l = vec![a.clone()];
        assert_eq!(put(&mut l, vec![e("192.0.2.1", "aa", "2")]), 0, "derselbe Schlüssel ändert nichts");
        assert_eq!(put(&mut l, vec![e("192.0.2.1", "bb", "2"), e("192.0.2.2", "cc", "2")]), 2);
        assert_eq!((l.len(), l[0].id, l[0].fingerprint.as_str()), (2, a.id, "bb"));
        let web = TrustEntry { target: Some("ziel".into()), kind: TrustKind::Web, ..e("192.0.2.1", "aa", "1") };
        assert_eq!(put(&mut l, vec![web.clone(), TrustEntry { target: Some("anderes".into()), ..web }]), 2, "je Ziel ein eigener Eintrag");
    }

    #[test]
    fn merge_keeps_both_sides() {
        let (a, b) = (e("a", "1", "1"), e("b", "1", "1"));
        let base = vec![a.clone(), b.clone()];
        // Ich: c neu, a gelöscht. Gegenüber: d neu, b geändert.
        let (c, d) = (e("c", "1", "2"), e("d", "1", "2"));
        let b2 = TrustEntry { fingerprint: "2".into(), accepted: "3".into(), ..b.clone() };
        let r = merge(&base, &[b.clone(), c.clone()], &[a.clone(), b2.clone(), d.clone()]);
        assert_eq!(r, vec![b2, d, c]);
        // Beide dieselbe Stelle neu: der spätere gilt, kein doppelter Eintrag.
        let r = merge(&base, &[a.clone(), b.clone(), e("x", "alt", "1")], &[a, b, e("x", "neu", "2")]);
        assert_eq!(r.iter().filter(|t| t.host == "x").map(|t| t.fingerprint.as_str()).collect::<Vec<_>>(), ["neu"]);
        assert!(merge(&base, &[], &base).is_empty(), "alles gelöscht");
    }

    #[test]
    fn locked_database_keeps_nothing() {
        let s = TrustStore::default();
        assert!(!s.accept_certificate(TrustKind::Vnc, "h", 5900, "aa"));
        assert!(s.certificate(TrustKind::Vnc, "h", 5900).is_none());
        s.load(Vec::new(), true);
        assert!(s.accept_certificate(TrustKind::Vnc, "h", 5900, "aa"));
        s.load(Vec::new(), true);
        assert_eq!(s.certificate(TrustKind::Vnc, "H", 5900).as_deref(), Some("aa"), "gilt auch vor der Übernahme in den Index");
        assert_eq!(s.take_added().len(), 1);
        s.clear();
        assert!(s.entries().is_empty() && !s.writable());
    }

    #[test]
    fn host_and_port() {
        assert_eq!(split_host_port("[2001:db8::1]:4343"), Some(("2001:db8::1".into(), 4343)));
        assert_eq!(split_host_port("192.0.2.1:443"), Some(("192.0.2.1".into(), 443)));
        assert_eq!(split_host_port("ohne"), None);
    }
}
