//! Befehlszeilen-Sitzungen zu Netzgeräten: Anmeldung per SSH oder Telnet, Befehle in einer interaktiven CLI mit
//! Eingabeaufforderung. Herstellerneutral; die Erweiterungen nutzen sie über den Dienst mit Tickets
//! (`cli_service.rs`), ohne Zugangsdaten zu sehen.
//!
//! Die Sitzung kennt die Eigenheiten gängiger Switch-Befehlszeilen: Begrüßung „Press any key to continue“,
//! Steuerzeichen (VT100) in der Ausgabe, Seitenumbruch „-- MORE --“ und Eingabeaufforderungen auf `#` oder `>`.
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::{Duration, Instant};

pub use rj_plugin_api::cli::{is_partial_prompt, is_prompt, lock, parse_help, raw_cut, raw_short, CliError, Session, HELP, WAIT};



thread_local! {
    /// Abbruchbedingung des laufenden Dialogs in diesem Faden (siehe [`mit_abbruch`]).
    static ABBRUCH: std::cell::RefCell<Option<std::sync::Arc<dyn Fn() -> bool + Send + Sync>>> = const { std::cell::RefCell::new(None) };
}

/// Text, mit dem ein abgebrochener Dialog endet.
pub const ABGEBROCHEN: &str = "Abgebrochen";

/// `run` mit einer Abbruchbedingung: Die Dialogschleifen in diesem Faden fragen sie regelmäßig ab und enden dann.
pub fn mit_abbruch<R>(bedingung: std::sync::Arc<dyn Fn() -> bool + Send + Sync>, run: impl FnOnce() -> R) -> R {
    let vorher = ABBRUCH.with(|a| a.replace(Some(bedingung)));
    let r = run();
    ABBRUCH.with(|a| *a.borrow_mut() = vorher);
    r
}

/// Soll der laufende Dialog in diesem Faden enden?
pub fn abgebrochen() -> bool {
    ABBRUCH.with(|a| a.borrow().as_ref().is_some_and(|f| f()))
}

/// Frist je Hilfeabfrage.
const HELP_LIMIT: Duration = Duration::from_secs(8);

/// Senden eines Befehls. Hilfeabfrage: erst den Text mit Leerzeichen (ohne Zeilenende), auf sein Echo warten
/// (höchstens 2 s), dann `?` einzeln – wie getippt. In einem Stück nehmen manche Switches das `?` als Zeichen in die
/// Zeile statt als Hilfeaufruf.
fn send_cmd(chan: &mut dyn Chan, cmd: &str, buf: &mut Vec<u8>) -> Result<(), CliError> {
    let Some(h) = cmd.strip_prefix(HELP).map(str::trim) else {
        return chan.send(format!("{cmd}\r").as_bytes()).map_err(CliError::Other);
    };
    let from = buf.len();
    chan.send(format!("{h} ").as_bytes()).map_err(CliError::Other)?;
    let until = Instant::now() + Duration::from_secs(2);
    while Instant::now() < until {
        if let Ok(Some(d)) = chan.recv(Duration::from_millis(100)) {
            buf.extend_from_slice(&d);
        }
        // Echo, auch umgebrochen („interface “ / „35 speed-d“ / „uplex “).
        let joined: String = clean(&buf[from..]).lines().collect();
        if joined.contains(h) {
            break;
        }
    }
    chan.send(b"?").map_err(CliError::Other)
}

/// Löschen der Eingabezeile nach einer Hilfeabfrage: Rücktasten (DEL) für den Text, das Leerzeichen und etwas
/// Reserve, dann Enter.
fn erase_line(typed: &str) -> Vec<u8> {
    let mut v = vec![0x7f_u8; typed.chars().count() + 1 + 4];
    v.push(b'\r');
    v
}

/// Eingabezeile mit angefangenem Befehl nach der Hilfeliste, auch über mehrere Zeilen umgebrochen: die letzte Zeile ab
/// `from`, die mit einer Eingabeaufforderung beginnt, zusammen mit den folgenden Zeilen endet auf `typed`.
fn partial_prompt_at(lines: &[&str], from: usize, typed: &str) -> bool {
    let Some(i) = (from..lines.len()).rev().find(|&i| lines[i].split_whitespace().next().is_some_and(|t| is_prompt(t) || is_partial_prompt(lines[i], typed))) else { return false };
    let joined: String = lines[i..].concat();
    is_partial_prompt(&joined, typed)
}

/// Gerätename aus einer Eingabeaufforderung mit Leerzeichen, wie sie direkt nach der Anmeldung steht (manche Switches
/// erlaubt Leerzeichen im Namen: „SW1 Halle#“). Nur kurze Zeilen, die auf `#` oder `>` enden und sonst keine
/// Sonderzeichen tragen; Tabellenköpfe wie „Serial #“ stehen nie allein nach der Anmeldung.
fn learn_prompt(line: &str) -> Option<String> {
    let l = line.trim();
    let base = l.strip_suffix('#').or_else(|| l.strip_suffix('>'))?.trim_end();
    let ok = !base.is_empty() && base.len() <= 64 && base.contains(' ') && !base.contains(['#', '>', ':', '(', ')']);
    ok.then(|| base.to_string())
}

/// Gerätename aus einer Eingabeaufforderung ohne Leerzeichen („geraet-1#“ → „geraet-1“), damit Untermodi mit Leerzeichen
/// erkannt werden („geraet-1 (config) # “, „geraet-1 (Profil "x") # “).
pub(crate) fn prompt_base(line: &str) -> Option<String> {
    let l = line.trim();
    let base = l.strip_suffix('#').or_else(|| l.strip_suffix('>'))?;
    (!base.is_empty() && !base.contains(['(', ')', '#', '>'])).then(|| base.to_string())
}

/// Eingabeaufforderung: wie [`is_prompt`] oder der gelernte Gerätename, auch im Untermodus mit Klammerteil, mit oder
/// ohne Leerzeichen davor und danach („SW1 Halle(config)#“, „geraet-1 (config) #“, „geraet-1 (Regel "x") #“).
pub(crate) fn prompt_with(line: &str, learned: Option<&str>) -> bool {
    if is_prompt(line) {
        return true;
    }
    let Some(base) = learned else { return false };
    let l = line.trim();
    let Some(rest) = l.strip_prefix(base) else { return false };
    let Some(rest) = rest.strip_suffix('#').or_else(|| rest.strip_suffix('>')) else { return false };
    let r = rest.trim();
    r.is_empty() || (r.len() >= 2 && r.starts_with('(') && r.ends_with(')') && !r.contains('#'))
}



/// Kanal zu einem Gerät: Daten lesen (mit Frist) und schreiben.
pub trait Chan {
    /// Neue Daten; `Ok(None)` bei Fristablauf, `Err` bei geschlossener Verbindung.
    fn recv(&mut self, timeout: Duration) -> Result<Option<Vec<u8>>, String>;
    fn send(&mut self, data: &[u8]) -> Result<(), String>;
}



/// Steuerzeichen entfernen: VT100-Folgen (ESC [ … Buchstabe, ESC einzeln), Rücktaste samt Zeichen, `\r`. Eine
/// Cursor-Positionierung (ESC [ … H bzw. f) wird zum Zeilenumbruch: manche Switches setzen die Eingabeaufforderung
/// damit an den Zeilenanfang, ohne einen Umbruch zu senden.
pub fn clean(raw: &[u8]) -> String {
    let s = String::from_utf8_lossy(raw);
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        match c {
            '\u{1b}' => match it.peek() {
                Some('[') => {
                    it.next();
                    // Parameter bis zum abschließenden Buchstaben.
                    while let Some(&n) = it.peek() {
                        it.next();
                        if n.is_ascii_alphabetic() || n == '@' || n == '~' {
                            if (n == 'H' || n == 'f') && !out.is_empty() && !out.ends_with('\n') {
                                out.push('\n');
                            }
                            break;
                        }
                    }
                }
                Some(_) => {
                    it.next();
                }
                None => {}
            },
            '\u{8}' => {
                out.pop();
            }
            '\r' => {}
            c if c.is_control() && c != '\n' && c != '\t' => {}
            c => out.push(c),
        }
    }
    out
}

fn last_line(text: &str) -> &str {
    text.lines().rev().find(|l| !l.trim().is_empty()).map(str::trim).unwrap_or("")
}


fn lower_tail(text: &str, n: usize) -> String {
    let start = text.len().saturating_sub(n);
    let start = (start..text.len()).find(|i| text.is_char_boundary(*i)).unwrap_or(text.len());
    text[start..].to_lowercase()
}

/// Interaktive Sitzung: optional anmelden (`login`: Benutzer, Kennwort – bei Telnet), Begrüßung bestätigen, auf die
/// Eingabeaufforderung warten, dann je Befehl senden und lesen, bis nach dem Echo die nächste Eingabeaufforderung
/// kommt. Gesamtfrist `limit`.
pub fn run(chan: &mut dyn Chan, login: Option<(&str, &str)>, cmds: &[&str], limit: Duration) -> Result<Session, CliError> {
    let mut log = String::new();
    run_logged(chan, login, cmds, limit, &mut log)
}

/// Wie [`run`]; `log` erhält die bereinigte Antwort des Geräts über die ganze Sitzung (auch bei Fehlern; das Kennwort
/// zeigt kein Gerät an), für „Rohantwort kopieren“.
pub fn run_logged(chan: &mut dyn Chan, login: Option<(&str, &str)>, cmds: &[&str], limit: Duration, log: &mut String) -> Result<Session, CliError> {
    let steps: Vec<Step> = cmds.iter().map(|c| Step { command: c.to_string(), answers: Vec::new() }).collect();
    run_steps_logged(chan, login, &steps, limit, log)
}

/// Befehl einer Switch-Sitzung mit möglichen Rückfragen des Geräts: erscheint nach dem Echo ein Teiltext
/// (`prompt`), wird `answer` gesendet (sooft die Rückfrage erscheint); `secret` = die Antwort ist ein Kennwort und
/// steht nirgends im Protokoll (das Gerät zeigt sie ohnehin nicht an).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Step {
    pub command: String,
    pub answers: Vec<StepAnswer>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StepAnswer {
    pub prompt: String,
    pub answer: String,
    pub secret: bool,
    /// Bedingte Antwort: `answer` nur, wenn einer der erwarteten Texte seit der letzten Eingabe in der Ausgabe steht, sonst
    /// der zweite Wert (siehe [`rj_plugin_api::CheckedAnswer`]).
    pub only_if: Option<(Vec<String>, String)>,
}

impl StepAnswer {
    /// Antwort zum Text, den das Gerät seit der letzten Eingabe gezeigt hat.
    fn reply(&self, shown: &str) -> &str {
        match &self.only_if {
            Some((expected, otherwise)) if !expected.iter().any(|e| shows(shown, e)) => otherwise,
            _ => &self.answer,
        }
    }
}

/// Steht `wanted` als ganzes Wort in `text`? Zeilenumbrüche innerhalb des Wortes zählen nicht; ein längeres Wort, das
/// `wanted` nur enthält, gilt nicht.
fn shows(text: &str, wanted: &str) -> bool {
    let w: Vec<char> = wanted.trim().chars().collect();
    if w.is_empty() {
        return false;
    }
    let t: Vec<char> = text.chars().filter(|c| *c != '\r').collect();
    let part = |c: char| c.is_alphanumeric() || matches!(c, '+' | '/' | '=' | ':' | '-' | '_');
    (0..t.len()).any(|i| {
        if i > 0 && part(t[i - 1]) {
            return false;
        }
        let (mut j, mut k) = (i, 0);
        while j < t.len() && k < w.len() {
            if t[j] == w[k] {
                k += 1;
            } else if k == 0 || t[j] != '\n' {
                return false;
            }
            j += 1;
        }
        k == w.len() && t.get(j).is_none_or(|c| !part(*c))
    })
}

impl Step {
    pub fn cmd(c: &str) -> Self {
        Step { command: c.to_string(), answers: Vec::new() }
    }
}

/// Wie [`run_logged`], je Befehl mit Rückfragen (siehe [`Step`]).
pub fn run_steps_logged(chan: &mut dyn Chan, login: Option<(&str, &str)>, steps: &[Step], limit: Duration, log: &mut String) -> Result<Session, CliError> {
    let cmds: Vec<&str> = steps.iter().map(|s| s.command.as_str()).collect();
    // Länge der Rohantwort bei der letzten beantworteten Rückfrage (dieselbe Rückfrage nur einmal je Erscheinen).
    let mut answered_at = 0usize;
    // Antworten je Befehl zählen: ein Kennwort höchstens einmal (eine erneute Abfrage hieße „falsch“, und manche
    // Geräte zeichnen die Abfragezeile mehrfach neu), andere Rückfragen höchstens dreimal.
    let mut answered_n: Vec<u32> = Vec::new();
    // Zeitpunkt der letzten Daten: Rückfragen erst beantworten, wenn das Gerät kurz still ist (manche zeichnen die
    // Abfragezeile mehrfach neu; jede Wiederholung würde sonst eine weitere Antwort auslösen, die das Gerät später als
    // Befehl ausführt).
    let mut last_data = Instant::now();
    let begin = Instant::now();
    let deadline = begin + limit;
    let mut timed_out = false;
    let mut times: Vec<f32> = Vec::new();
    let mut buf: Vec<u8> = Vec::new();
    let mut user_sent = false;
    let mut pass_sent = 0;
    let mut keys = 0;
    // Gelernter Gerätename mit Leerzeichen (siehe `learn_prompt`).
    let mut learned: Option<String> = None;
    let mut idx = 0usize;
    let mut started = false;
    let mut mark = 0usize;
    let mut outputs = Vec::new();
    // Länge der Rohantwort beim letzten Weiterblättern (je Seitenumbruch nur einmal Leertaste).
    let mut more_at = usize::MAX;
    // Ohne erkennbare Eingabeaufforderung nach 4 s trotzdem anfangen.
    let mut quiet_since = Instant::now();
    // Beginn der laufenden Hilfeabfrage (Frist 8 s; danach weiter mit dem, was da ist).
    let mut help_since = Instant::now();
    loop {
        if abgebrochen() {
            log.push_str(&clean(&buf));
            return Err(CliError::Other(ABGEBROCHEN.into()));
        }
        if Instant::now() >= deadline {
            timed_out = true;
            break;
        }
        match chan.recv(Duration::from_millis(300)) {
            Ok(Some(d)) => {
                buf.extend_from_slice(&d);
                quiet_since = Instant::now();
                last_data = Instant::now();
            }
            Ok(None) => {}
            Err(e) => {
                if started || !outputs.is_empty() {
                    break;
                }
                log.push_str(&clean(&buf));
                return Err(CliError::Other(e));
            }
        }
        let text = clean(&buf);
        let tail = lower_tail(&text, 200);
        if !started {
            if let Some((user, pass)) = login {
                if !user_sent && (tail.ends_with("username:") || tail.ends_with("login:") || tail.trim_end().ends_with("username:") || tail.trim_end().ends_with("login:")) {
                    chan.send(format!("{user}\r").as_bytes()).map_err(CliError::Other)?;
                    user_sent = true;
                    log.push_str(&clean(&buf));
                    buf.clear();
                    continue;
                }
                if tail.trim_end().ends_with("password:") {
                    if pass_sent >= 1 {
                        {
                    log.push_str(&clean(&buf));
                    return Err(CliError::Auth);
                }
                    }
                    chan.send(format!("{pass}\r").as_bytes()).map_err(CliError::Other)?;
                    pass_sent += 1;
                    log.push_str(&clean(&buf));
                    buf.clear();
                    continue;
                }
            }
            if tail.contains("invalid password") || tail.contains("login incorrect") || tail.contains("access denied") || tail.contains("authentication failed") {
                {
                    log.push_str(&clean(&buf));
                    return Err(CliError::Auth);
                }
            }
            if tail.contains("press any key") && keys < 3 {
                chan.send(b" ").map_err(CliError::Other)?;
                keys += 1;
                log.push_str(&clean(&buf));
                    buf.clear();
                continue;
            }
            // Eingabeaufforderung mit Leerzeichen im Namen: nach der Anmeldung lernen, danach wie jede andere behandeln.
            // Ohne Leerzeichen (z. B. „geraet-1#“): den Namen ebenso lernen, damit Untermodi wie „geraet-1 (config) #“ gelten.
            if learned.is_none() {
                let l = last_line(&text);
                learned = if is_prompt(l) { prompt_base(l) } else { learn_prompt(l) };
            }
            let prompt = prompt_with(last_line(&text), learned.as_deref());
            if prompt || quiet_since.elapsed() > Duration::from_secs(4) {
                if cmds.is_empty() {
                    break;
                }
                started = true;
                log.push_str(&clean(&buf));
                    buf.clear();
                mark = 0;
                send_cmd(chan, cmds[0], &mut buf)?;
                help_since = Instant::now();
            }
            continue;
        }
        // Seitenumbruch trotz „no page“: weiterblättern (auch „-- MORE --, next page: Space, …“ in der letzten Zeile).
        let last = tail.trim_end().rsplit('\n').next().unwrap_or("");
        if last.contains("-- more --") || last.contains("--more--") {
            if more_at != buf.len() {
                more_at = buf.len();
                chan.send(b" ").map_err(CliError::Other)?;
            }
            continue;
        }
        // Ab dem letzten Befehl, nach Bytes der Rohantwort (der bereinigte Text kann durch Rücktasten kürzer werden).
        let seg = clean(&buf[mark.min(buf.len())..]);
        let lines: Vec<&str> = seg.lines().collect();
        let help = cmds[idx].strip_prefix(HELP).map(str::trim);
        let cmd = help.unwrap_or(cmds[idx]);
        // Echo des Befehls: auch über mehrere Zeilen verteilt (manche Switches setzen den Cursor mitten im Echo neu).
        let echo = {
            let mut joined = String::new();
            lines.iter().position(|l| {
                joined.push_str(l);
                joined.contains(cmd)
            })
        };
        // Hilfe nach Fristablauf: auch ohne erkanntes Echo bzw. ohne Zeilen weiter.
        let help_over = help.is_some() && help_since.elapsed() > HELP_LIMIT;
        let echo = echo.or_else(|| help_over.then_some(0));
        if let Some(echo) = echo {
            if let Some(last) = lines.iter().rposition(|l| !l.trim().is_empty()).or_else(|| help_over.then_some(0)) {
                let partial = |h: &str| last > echo && partial_prompt_at(&lines, echo + 1, h);
                let done = match help {
                    Some(h) => partial(h) || help_over,
                    None => last > echo && prompt_with(lines[last], learned.as_deref()),
                };
                if done {
                    // Hilfe nach Fristablauf: alles nach dem Echo, ohne angefangene Eingabezeile.
                    let end = match help {
                        // Bis vor die (ggf. umgebrochene) Eingabezeile.
                        Some(h) if partial(h) => (echo + 1..lines.len()).rev().find(|&i| lines[i].split_whitespace().next().is_some_and(is_prompt) && is_partial_prompt(&lines[i..].concat(), h)).unwrap_or(last),
                        Some(_) => last + 1,
                        None => last,
                    }
                    .min(lines.len());
                    let out: Vec<&str> = lines[(echo + 1).min(end)..end].iter().copied().filter(|l| !l.contains("-- MORE --")).collect();
                    outputs.push(out.join("\n"));
                    times.push(begin.elapsed().as_secs_f32());
                    idx += 1;
                    if let Some(h) = help {
                        // Angefangenen Befehl nie ausführen – manche sind vollständig (etwa
                        // „interface 5 flow-control“ oder „speed auto“): Zeile mit Rücktasten leeren (einige mehr
                        // als getippt), dann Enter auf der leeren Zeile und auf die Eingabeaufforderung warten.
                        chan.send(&erase_line(h)).map_err(CliError::Other)?;
                        let from = buf.len();
                        let until = (Instant::now() + Duration::from_secs(8)).min(deadline);
                        while Instant::now() < until {
                            if let Ok(Some(d)) = chan.recv(Duration::from_millis(300)) {
                                buf.extend_from_slice(&d);
                            }
                            let seg = clean(&buf[from..]);
                            if seg.lines().filter(|l| !l.trim().is_empty()).count() >= 1 && prompt_with(last_line(&seg), learned.as_deref()) {
                                break;
                            }
                        }
                    }
                    mark = buf.len();
                    // Pause zwischen zwei Befehlen („#wait 10“, z. B. Kaltstart): weiter lesen, nichts senden.
                    while idx < cmds.len() {
                        let Some(secs) = cmds[idx].strip_prefix(WAIT).and_then(|x| x.trim().parse::<u64>().ok()) else { break };
                        let until = Instant::now() + Duration::from_secs(secs);
                        while Instant::now() < until {
                            if let Ok(Some(d)) = chan.recv(Duration::from_millis(300)) {
                                buf.extend_from_slice(&d);
                            }
                        }
                        outputs.push(String::new());
                        times.push(begin.elapsed().as_secs_f32());
                        idx += 1;
                        mark = buf.len();
                    }
                    if idx == cmds.len() {
                        break;
                    }
                    send_cmd(chan, cmds[idx], &mut buf)?;
                    help_since = Instant::now();
                    answered_at = buf.len();
                    answered_n.clear();
                } else if buf.len() > answered_at && last_data.elapsed() >= Duration::from_millis(700) {
                    // Rückfrage des Geräts nach dem Befehl (Kennwort, „(y/n)“ …): mit der vorgesehenen Antwort weiter.
                    // Nur, wenn die Rückfrage in der letzten Zeile steht und erst nach der vorigen Antwort kam – sonst
                    // würde dieselbe Abfrage bei jedem weiteren Datenblock erneut beantwortet.
                    let since = clean(&buf[answered_at.max(mark).min(buf.len())..]);
                    let ll = last_line(&since).to_lowercase();
                    if answered_n.len() != steps[idx].answers.len() {
                        answered_n = vec![0; steps[idx].answers.len()];
                    }
                    if let Some((i, a)) = steps[idx].answers.iter().enumerate().find(|(i, a)| !a.prompt.is_empty() && ll.contains(&a.prompt.to_lowercase()) && answered_n[*i] < if a.secret { 1 } else { 3 }) {
                        chan.send(format!("{}\r", a.reply(&since)).as_bytes()).map_err(CliError::Other)?;
                        answered_n[i] += 1;
                        answered_at = buf.len();
                    }
                }
            }
        }
    }
    let text = clean(&buf);
    log.push_str(&text);
    if let Some(path) = std::env::var_os("RJ_CLI_DUMP") {
        let mut dump = format!("\n===== Switch-Sitzung {} (Befehle: {}; idx {idx}, timed_out {timed_out})\n", chrono_like_now(), cmds.iter().map(|c| crate::redact::mask_output(c)).collect::<Vec<_>>().join(" | "));
        // Werte, die diese Sitzung selbst kennt (Anmeldung, geheime Antworten), und alles hinter Schlüsselwörtern.
        let known = login.iter().map(|(_, p)| p.to_string()).chain(steps.iter().flat_map(|s| s.answers.iter().filter(|a| a.secret).map(|a| a.answer.clone())));
        dump.push_str(&crate::redact::mask_output(&known.filter(|k| k.chars().count() >= 4).fold(text.clone(), |t, k| t.replace(&k, "[entfernt]"))));
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
            use std::io::Write as _;
            let _ = f.write_all(dump.as_bytes());
        }
    }
    if started && idx < cmds.len() {
        // Unvollständig: was da ist.
        outputs.push(clean(&buf[mark.min(buf.len())..]));
        times.push(begin.elapsed().as_secs_f32());
    }
    if !started && login.is_some() && !user_sent {
        return Err(CliError::Other("Keine Anmeldeaufforderung erhalten".into()));
    }
    Ok(Session { outputs, text, times, timed_out })
}

/// Telnet über TCP: Optionsverhandlung (IAC) wird beantwortet – Echo und „Suppress Go Ahead“ vom Gerät
/// angenommen, alles andere abgelehnt – und aus den Daten entfernt.
pub struct Telnet {
    sock: TcpStream,
}

impl Telnet {
    pub fn connect(ip: std::net::IpAddr, port: u16, timeout: Duration) -> Result<Telnet, String> {
        let sock = TcpStream::connect_timeout(&SocketAddr::new(ip, port), timeout).map_err(|e| format!("Telnet {ip}:{port}: {e}"))?;
        let _ = sock.set_nodelay(true);
        Ok(Telnet { sock })
    }
}

/// IAC-Folgen aus `data` entfernen und die Antworten dazu liefern.
pub fn telnet_filter(data: &[u8]) -> (Vec<u8>, Vec<u8>) {
    const IAC: u8 = 255;
    const DONT: u8 = 254;
    const DO: u8 = 253;
    const WONT: u8 = 252;
    const WILL: u8 = 251;
    const SB: u8 = 250;
    const SE: u8 = 240;
    let mut out = Vec::with_capacity(data.len());
    let mut reply = Vec::new();
    let mut i = 0;
    while i < data.len() {
        if data[i] != IAC {
            out.push(data[i]);
            i += 1;
            continue;
        }
        match data.get(i + 1) {
            Some(&IAC) => {
                out.push(IAC);
                i += 2;
            }
            Some(&c @ (DO | DONT | WILL | WONT)) => {
                if let Some(&opt) = data.get(i + 2) {
                    match c {
                        // Gerät will echoen bzw. ohne Go-Ahead arbeiten: annehmen, sonst ablehnen.
                        WILL => reply.extend_from_slice(&[IAC, if opt == 1 || opt == 3 { DO } else { DONT }, opt]),
                        DO => reply.extend_from_slice(&[IAC, WONT, opt]),
                        _ => {}
                    }
                }
                i += 3;
            }
            Some(&SB) => {
                // Unterverhandlung bis IAC SE überspringen.
                let mut j = i + 2;
                while j + 1 < data.len() && !(data[j] == IAC && data[j + 1] == SE) {
                    j += 1;
                }
                i = j + 2;
            }
            Some(_) => i += 2,
            None => i += 1,
        }
    }
    (out, reply)
}

impl Chan for Telnet {
    fn recv(&mut self, timeout: Duration) -> Result<Option<Vec<u8>>, String> {
        let _ = self.sock.set_read_timeout(Some(timeout.max(Duration::from_millis(10))));
        let mut b = [0u8; 4096];
        match self.sock.read(&mut b) {
            Ok(0) => Err("Verbindung geschlossen".into()),
            Ok(n) => {
                let (data, reply) = telnet_filter(&b[..n]);
                if !reply.is_empty() {
                    let _ = self.sock.write_all(&reply);
                }
                Ok(Some(data))
            }
            Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => Ok(None),
            Err(e) => Err(e.to_string()),
        }
    }

    fn send(&mut self, data: &[u8]) -> Result<(), String> {
        self.sock.write_all(data).map_err(|e| e.to_string())
    }
}

/// SSH-Shell als Kanal (blockierend über die Laufzeit der Verbindung).
pub struct SshChan<'a> {
    pub rt: &'a tokio::runtime::Runtime,
    pub shell: rj_ssh::client::Shell,
}

impl Chan for SshChan<'_> {
    fn recv(&mut self, timeout: Duration) -> Result<Option<Vec<u8>>, String> {
        match wait_for(self.rt, timeout, self.shell.events.recv()) {
            Ok(Some(rj_ssh::client::ShellEvent::Data(d))) => Ok(Some(d)),
            Ok(Some(_)) | Ok(None) => Err("Verbindung geschlossen".into()),
            Err(_) => Ok(None),
        }
    }

    fn send(&mut self, data: &[u8]) -> Result<(), String> {
        self.rt.block_on(self.shell.write(data)).map_err(|e| e.to_string())
    }
}

/// Auf `fut` höchstens `timeout` warten. Der Zeitgeber wird erst innerhalb der Laufzeit angelegt (außerhalb fehlt der
/// Tokio-Kontext: Panik „there is no reactor running“).
pub fn wait_for<F: std::future::Future>(rt: &tokio::runtime::Runtime, timeout: Duration, fut: F) -> Result<F::Output, tokio::time::error::Elapsed> {
    rt.block_on(async { tokio::time::timeout(timeout, fut).await })
}

// Gemeinsam für Dienst, Inventar und Suche



/// Zugangsdaten für eine Serie (aufgelöst, mit Kennwort) – für die Anmeldung.
#[derive(Clone)]
pub struct Cred {
    pub name: &'static str,
    pub payload: rj_ipc::CredentialPayload,
}



/// SSH-Sitzung zu einem Switch; mit `legacy` auch ältere Verfahren (SHA-1-Schlüsselaustausch, CBC).
pub fn ssh_try(ip: std::net::Ipv4Addr, c: &Cred, legacy: bool, known: &rj_ssh::known_hosts::KnownHosts, cmds: &[&str], limit: Duration, log: &mut String) -> Result<Session, CliError> {
    let steps: Vec<Step> = cmds.iter().map(|c| Step::cmd(c)).collect();
    ssh_try_steps(ip, c, legacy, known, &steps, limit, log)
}

/// Wie [`ssh_try`], je Befehl mit Rückfragen (siehe [`Step`]).
pub fn ssh_try_steps(ip: std::net::Ipv4Addr, c: &Cred, legacy: bool, known: &rj_ssh::known_hosts::KnownHosts, steps: &[Step], limit: Duration, log: &mut String) -> Result<Session, CliError> {
    let spec = crate::cli_service::JobSpec { protocol: rj_core::Protocol::Ssh, host: ip.to_string(), port: 22, credentials: c.payload.clone(), transport: None, legacy };
    match crate::overview::remote::ssh_open(&spec, 22, known.clone()) {
        Ok((rt, conn, _, _, _)) => match rt.block_on(conn.open_shell("vt100", 200, 50)) {
            Ok(shell) => {
                let mut ch = SshChan { rt: &rt, shell };
                let r = run_steps_logged(&mut ch, None, steps, limit, log);
                // Hat das Gerät die Sitzung schon beendet (z. B. nach seiner Leerlauffrist), antwortet es auf das
                // Schließen nicht mehr: höchstens 5 s warten.
                let _ = wait_for(&rt, Duration::from_secs(5), ch.shell.close());
                let _ = wait_for(&rt, Duration::from_secs(5), conn.disconnect());
                r
            }
            Err(e) => Err(CliError::Other(e.to_string())),
        },
        // Zuerst: Im Fingerabdruck können beliebige Buchstabenfolgen stehen.
        Err(e) if rj_plugin_api::host_key_changed(&e) => Err(CliError::Other(e)),
        Err(e) if e.to_lowercase().contains("anmeld") || e.to_lowercase().contains("auth") => Err(CliError::Auth),
        Err(e) => Err(CliError::Other(e)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;

    /// Nachgestellter Switch mit Leerzeichen im Namen (Rohantwort eines echten Geräts vom 24.11.2026, ohne Adressen):
    /// Hinweistext, „Press any key“, dann „SW1 Halle# “; je Befehl Echo, Ausgabe und Eingabeaufforderung.
    struct Switch {
        out: VecDeque<Vec<u8>>,
        line: String,
        after_key: bool,
    }

    impl Switch {
        fn new() -> Self {
            let banner = "Beispiel X100 Switch\r\nSoftware revision AB.16.11.0027\r\n\r\n (C) Copyright 2025 Beispiel GmbH\r\n\r\nPress any key to continue";
            Switch { out: VecDeque::from([banner.as_bytes().to_vec()]), line: String::new(), after_key: false }
        }
    }

    impl Chan for Switch {
        fn recv(&mut self, _timeout: Duration) -> Result<Option<Vec<u8>>, String> {
            Ok(self.out.pop_front())
        }
        fn send(&mut self, data: &[u8]) -> Result<(), String> {
            if !self.after_key {
                self.after_key = true;
                self.out.push_back(b"\r\nYour previous successful login (as manager) was on 2026-01-01 08:00:00\r\nSW1 Halle# ".to_vec());
                return Ok(());
            }
            self.line.push_str(&String::from_utf8_lossy(data));
            if let Some(cmd) = self.line.strip_suffix('\r').or_else(|| self.line.strip_suffix('\n')).map(|c| c.trim().to_string()) {
                self.line.clear();
                let body = match cmd.as_str() {
                    "show version" => "Image stamp:    /build/beispiel\r\n Software revision  : AB.16.11.0027\r\n",
                    "show system" => " System Name        : SW1 Halle\r\n Serial Number      : CN00000000\r\n",
                    _ => "",
                };
                self.out.push_back(format!("{cmd}\r\n{body}\r\nSW1 Halle# ").into_bytes());
            }
            Ok(())
        }
    }

    /// Ein hängender Dialog endet sofort, wenn der Lauf abgebrochen wird (nicht erst an der Gesamtfrist).
    #[test]
    fn abbruch_beendet_haengenden_dialog() {
        struct Stumm;
        impl Chan for Stumm {
            fn recv(&mut self, t: Duration) -> Result<Option<Vec<u8>>, String> {
                std::thread::sleep(t.min(Duration::from_millis(50)));
                Ok(None)
            }
            fn send(&mut self, _: &[u8]) -> Result<(), String> {
                Ok(())
            }
        }
        let start = Instant::now();
        let ab = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let a2 = ab.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            a2.store(true, std::sync::atomic::Ordering::SeqCst);
        });
        let mut log = String::new();
        let steps = [Step { command: "show version".into(), answers: Vec::new() }];
        let r = mit_abbruch(std::sync::Arc::new(move || ab.load(std::sync::atomic::Ordering::SeqCst)), || run_steps_logged(&mut Stumm, None, &steps, Duration::from_secs(60), &mut log));
        assert!(matches!(&r, Err(CliError::Other(e)) if e == ABGEBROCHEN), "{r:?}");
        assert!(start.elapsed() < Duration::from_secs(3));
        assert!(!abgebrochen(), "die Bedingung gilt nur während des Laufs");
    }

    #[test]
    fn prompt_with_spaces_in_the_switch_name_is_learned() {
        let s = run(&mut Switch::new(), None, &["no page", "show version", "show system"], Duration::from_secs(20)).unwrap();
        assert!(!s.timed_out, "alle Befehle beantwortet");
        assert_eq!(s.outputs.len(), 3);
        assert!(s.outputs[1].contains("AB.16.11.0027") && s.outputs[2].contains("SW1 Halle"), "{:?}", s.outputs);
    }

    #[test]
    fn learned_prompt_rules() {
        assert_eq!(learn_prompt("SW1 Halle# ").as_deref(), Some("SW1 Halle"));
        assert_eq!(learn_prompt("SW1 Halle>").as_deref(), Some("SW1 Halle"));
        assert_eq!(learn_prompt("sw-1#"), None, "ohne Leerzeichen gilt die normale Regel");
        assert!(prompt_with("SW1 Halle#", Some("SW1 Halle")) && prompt_with("SW1 Halle(config)#", Some("SW1 Halle")));
        assert!(!prompt_with("Name  IP Address  Serial #", Some("SW1 Halle")), "Tabellenkopf bleibt keine Eingabeaufforderung");
        assert!(!prompt_with("SW1 Halle uptime #", Some("SW1 Halle")));
        assert!(!prompt_with("Name  IP Address  Serial #", None));
        // Untermodi mit Leerzeichen vor und im Klammerteil.
        assert_eq!(prompt_base("geraet-1# ").as_deref(), Some("geraet-1"));
        assert!(prompt_with("geraet-1 (config) # ", Some("geraet-1")));
        assert!(prompt_with("geraet-1 (Regel \"gast\") # ", Some("geraet-1")));
        assert!(prompt_with("geraet-1 (Profil \"gast\") #", Some("geraet-1")));
        assert!(!prompt_with("geraet-1 uptime #", Some("geraet-1")));
        assert!(!prompt_with("Name  IP Address  Serial #", Some("geraet-1")));
    }

    /// Nachgestelltes Gerät mit Leerzeichen in der Eingabeaufforderung der Untermodi: „name# “, im Konfigurationsmodus
    /// „name (config) # “, im Profil „name (Profil "x") # “. Vor der Korrektur lief jede Sitzung nach `configure terminal`
    /// in die Zeitgrenze.
    struct LeerzeichenGeraet {
        out: VecDeque<Vec<u8>>,
        line: String,
        mode: String,
    }

    impl Chan for LeerzeichenGeraet {
        fn recv(&mut self, _timeout: Duration) -> Result<Option<Vec<u8>>, String> {
            Ok(self.out.pop_front())
        }
        fn send(&mut self, data: &[u8]) -> Result<(), String> {
            self.line.push_str(&String::from_utf8_lossy(data));
            if let Some(cmd) = self.line.strip_suffix('\r').or_else(|| self.line.strip_suffix('\n')).map(|c| c.trim().to_string()) {
                self.line.clear();
                let body = if cmd == "configure terminal" {
                    self.mode = " (config)".into();
                    "Hinweis des Geräts zum Konfigurationsmodus.\r\n"
                } else if let Some(p) = cmd.strip_prefix("profil ") {
                    self.mode = format!(" (Profil \"{p}\")");
                    ""
                } else if cmd == "exit" {
                    self.mode = " (config)".into();
                    ""
                } else if cmd == "end" {
                    self.mode.clear();
                    ""
                } else {
                    ""
                };
                let prompt = if self.mode.is_empty() { "geraet-1# ".to_string() } else { format!("geraet-1{} # ", self.mode) };
                self.out.push_back(format!("{cmd}\r\n{body}{prompt}").into_bytes());
            }
            Ok(())
        }
    }

    /// Gerät, das vor der Rückfrage einen Wert zeigt: Die Antwort hängt davon ab, nicht von der Rückfrage allein.
    struct FrageMitWert {
        out: VecDeque<Vec<u8>>,
        wert: &'static str,
        antwort: std::rc::Rc<std::cell::RefCell<String>>,
        gefragt: u8,
    }

    impl Chan for FrageMitWert {
        fn recv(&mut self, _t: Duration) -> Result<Option<Vec<u8>>, String> {
            std::thread::sleep(Duration::from_millis(20));
            Ok(self.out.pop_front())
        }
        fn send(&mut self, d: &[u8]) -> Result<(), String> {
            let t = String::from_utf8_lossy(d).trim().to_string();
            let o = match self.gefragt {
                0 => format!("{t}\r\nWeiter (y/n)? "),
                1 => format!("{t}\r\nWert des Servers ist {}.\r\nBekannt ist er nicht.\r\nAnnehmen (j/n/einmal)? ", self.wert),
                _ => {
                    *self.antwort.borrow_mut() = t.clone();
                    format!("{t}\r\ngeraet-1# ")
                }
            };
            self.gefragt += 1;
            self.out.push_back(o.into_bytes());
            Ok(())
        }
    }

    #[test]
    fn bedingte_antwort_haengt_vom_gezeigten_text_ab() {
        let frage = |wert: &'static str, erwartet: &[&str]| {
            let antwort = std::rc::Rc::new(std::cell::RefCell::new(String::new()));
            let mut g = FrageMitWert { out: VecDeque::from([b"\r\ngeraet-1# ".to_vec()]), wert, antwort: antwort.clone(), gefragt: 0 };
            let steps = [Step {
                command: "holen".into(),
                answers: vec![
                    StepAnswer { prompt: "(j/n/einmal)".into(), answer: "einmal".into(), secret: false, only_if: Some((erwartet.iter().map(|s| s.to_string()).collect(), "n".into())) },
                    StepAnswer { prompt: "(y/n)".into(), answer: "y".into(), secret: false, only_if: None },
                ],
            }];
            let s = run_steps_logged(&mut g, None, &steps, Duration::from_secs(20), &mut String::new()).unwrap();
            assert!(!s.timed_out && s.outputs[0].contains("Wert des Servers"), "{:?}", s.outputs);
            let a = antwort.borrow().clone();
            a
        };
        assert_eq!(frage("aa:bb:cc", &["11:22:33", "aa:bb:cc"]), "einmal");
        assert_eq!(frage("aa:bb:cc", &["11:22:33"]), "n", "anderer Wert");
        assert_eq!(frage("aa:bb:cc", &[]), "n", "nichts erwartet");
        assert_eq!(frage("aa:bb:cc:dd", &["aa:bb:cc"]), "n", "nur ein Teil des gezeigten Wertes");
    }

    #[test]
    fn gezeigter_wert_als_ganzes_wort() {
        assert!(shows("Wert: SHA256:abcDEF123.\n", "SHA256:abcDEF123"));
        assert!(shows("Wert: SHA256:abc\r\nDEF123\nWeiter?", "SHA256:abcDEF123"), "Umbruch mitten im Wert");
        assert!(!shows("Wert: SHA256:abcDEF1234", "SHA256:abcDEF123"), "länger");
        assert!(!shows("Wert: SHA256:ABCDEF123", "SHA256:abcDEF123"), "Groß- und Kleinschreibung zählt");
        assert!(!shows("x:SHA256:abc", "SHA256:abc") && !shows("abc", "") && !shows("", "abc"));
    }

    #[test]
    fn prompt_with_spaces_in_config_modes_ends_each_command() {
        let mut vc = LeerzeichenGeraet { out: VecDeque::from([b"\r\ngeraet-1# ".to_vec()]), line: String::new(), mode: String::new() };
        let cmds = ["configure terminal", "profil gast", "wert 30", "exit", "end"];
        let s = run(&mut vc, None, &cmds, Duration::from_secs(20)).unwrap();
        assert!(!s.timed_out, "jede Antwort endet mit einer erkannten Eingabeaufforderung: {:?}", s.outputs);
        assert_eq!(s.outputs.len(), cmds.len());
        assert!(s.outputs[0].contains("Konfigurationsmodus"), "{:?}", s.outputs);
    }
}

/// Zeitstempel für die Rohmitschrift (Sekunden seit 1970; ohne weitere Abhängigkeit).
fn chrono_like_now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}
