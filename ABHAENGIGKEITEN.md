# Abhängigkeiten und ältere Verfahren – Erläuterung zu `Cargo.lock`

`Cargo.lock` hält die genauen Fassungen aller Rust-Bibliotheken fest, kann aber keine Kommentare tragen. Diese Datei
erklärt, wann die Bibliotheken zuletzt geprüft wurden, welche Warnungen es gibt und warum sie hingenommen werden, und
welche älteren Verfahren das Programm bewusst unterstützt – jeweils mit dem Programmteil, der sie verwendet.

Die Datei richtet sich an Revisorinnen und Revisoren: Sie soll die Prüfung und Attestierung des Programms vereinfachen,
indem jede Auffälligkeit in `Cargo.lock` hier mit Grund, Ort im Programm und geplanter Ablösung nachzulesen ist.

## Letzte Prüfung

| | |
|---|---|
| Datum | 04.12.2026 |
| Programmversion | 0.1.83 |
| Werkzeug | `cargo audit` 0.23.0 mit der RustSec-Datenbank (<https://rustsec.org>) |
| Umfang | `Cargo.lock` des Programms: 624 Pakete, alle Plattformen und Merkmale |
| Ergebnis | **0 Schwachstellen.** 16 Warnungen (nicht mehr gepflegt, „unsound“, zurückgezogen), alle bewertet, siehe unten. |

Geprüft wird vor jeder Veröffentlichung. Eine neue Schwachstelle verhindert die Veröffentlichung; eine neue Warnung
wird bewertet und hier eingetragen, bevor veröffentlicht wird.

Erweiterungen sind nicht Teil dieser `Cargo.lock`: Sie bringen ihre Bibliotheken selbst mit und werden getrennt
geprüft. Die Prüfungsergebnisse legen wir Revisorinnen und Revisoren auf Wunsch vor.

## Bewertete Warnungen

| Paket (Fassung) | Warnung | Herkunft | Programmteil | Warum hingenommen | Ablösung |
|---|---|---|---|---|---|
| `heapless` 0.7.17 | unsound (RUSTSEC-2026-0574 bis -0582) | `postcard` | Nachrichten zwischen Hauptprogramm und den Verbindungsprozessen (`crates/ipc`) | Die betroffenen Funktionen (sortierte Listen, Deque, IndexMap, Treiber-Stapel) verwendet `postcard` beim Kodieren nicht; das Programm selbst nutzt `heapless` 0.9.4. | Mit einer `postcard`-Fassung auf `heapless` 0.9 |
| `atomic-polyfill` 1.0.3 | nicht mehr gepflegt (RUSTSEC-2023-0089) | `heapless` 0.7 | wie oben | Ohne Funktion auf den unterstützten Plattformen (Ersatz für fehlende atomare Befehle). | Mit `heapless` 0.9 |
| `chrono` 0.4.45 | nicht mehr gepflegt (RUSTSEC-2026-0543) | eigene Nutzung und `keepass` 0.15 | Zeitangaben der Schlüsseldatenbank (`crates/kdbx`), Import, Anzeige von Zeiten | Keine bekannte Schwachstelle; das KDBX-Format braucht verlässliche Zeitstempel. | Wechsel auf `time` zusammen mit `keepass` 0.17 |
| `zvariant`, `zvariant_derive` 4.2.0, `zbus_names` 3.0.0 | nicht mehr gepflegt (RUSTSEC-2026-0370/-0371/-0372) | `zbus` 4 über `keyring` 3 | Nur Linux: Ablage des Kennworts im Schlüsselbund des Desktops (Secret Service) | Keine bekannte Schwachstelle; nur lokal über D-Bus. | Mit `keyring` 4 (Test am Desktop nötig) |
| `async-executor` 1.14.0 | zurückgezogen (yanked) | `zbus` 4 | wie oben | Zurückgezogen ohne Sicherheitsmeldung. | Mit `keyring` 4 |
| `glib` 0.18.5 | unsound (RUSTSEC-2024-0429) | GTK3/WebKitGTK | Nur Linux: Web-Ansicht im Web-Prozess | Betrifft `VariantStrIter`, das der eigene Code nicht aufruft. | Mit GTK4-Bindungen (großer Umbau) |
| `proc-macro-error` 1.0.4 | nicht mehr gepflegt (RUSTSEC-2024-0370) | `glib-macros` (GTK3) | Nur beim Übersetzen, nicht im Programm enthalten | Läuft nur zur Übersetzungszeit. | Mit GTK4-Bindungen |

## Mehrere Fassungen kryptografischer Bibliotheken

Einige Bibliotheken stehen in zwei Fassungen in `Cargo.lock`, zum Beispiel `sha2` 0.10 und 0.11, `digest` 0.10 und
0.11, `aes` 0.8 und 0.9, `rand` 0.8, 0.9 und 0.10. Das sind zwei Generationen derselben Bibliotheksreihe
(RustCrypto bzw. `rand`), die nebeneinander gepflegt werden: Ein Teil der verwendeten Bibliotheken nutzt schon die
neue Generation, ein anderer noch die ältere. Keine dieser Fassungen hat eine gemeldete Schwachstelle. Die doppelten
Fassungen verschwinden, sobald alle beteiligten Bibliotheken auf die neue Generation umgestellt sind.

## Ältere Verfahren, die das Programm bewusst unterstützt

Diese Verfahren gelten heute als schwach. Das Programm unterstützt sie, weil ältere Server und Geräte nur sie können;
sie greifen nur dort, wo das Protokoll oder die Gegenstelle sie verlangt, oder wenn sie ausdrücklich eingeschaltet sind.

| Verfahren | Programmteil | Wozu | Wann aktiv | Abschaltbar |
|---|---|---|---|---|
| RC4 und MD4 (OpenSSL-Legacy-Provider) | RDP-Prozess (`crates/worker-rdp`) | NTLM-Anmeldung (NLA) an Windows-Zielen; NTLM verlangt MD4/RC4 | Nur im RDP-Prozess, nur für die Anmeldung | Nein, ohne sie scheitert die NLA-Anmeldung |
| Ältere SSH-Verfahren: SHA-1-Schlüsselaustausch, AES-CBC, HMAC-SHA1, DSA-Schlüssel; Stufe 2 zusätzlich 3DES und Diffie-Hellman-Gruppe 1 | SSH-Verbindungen und Tunnel (`crates/worker-ssh`) | Ältere Switches und Geräte ohne aktuelle Verfahren | Nur wenn unter Einstellungen → Sicherheit → Cipher-Suites zugelassen (Vorgabe: aus) und am Ziel „Ältere Verfahren“ gewählt; erst nach gescheitertem Schlüsselaustausch mit aktuellen Verfahren, nur für diese Verbindung, mit Hinweis im Protokoll | Ja (Vorgabe aus) |
| DES (VNC-Kennwortanmeldung) | VNC-Prozess (`crates/worker-vnc`) | Klassische VNC-Anmeldung; das RFB-Protokoll schreibt DES vor | Nur wenn der VNC-Server nichts anderes anbietet; VeNCrypt mit TLS hat Vorrang | Über die Wahl des VNC-Servers |
| MD5 mit Diffie-Hellman und AES-128 (RFB-Sicherheitstyp 30) | VNC-Prozess (`crates/worker-vnc`) | Anmeldung mit Benutzer und Kennwort an Servern, die diesen Typ verlangen | Nur bei solchen Servern | Über die Wahl des VNC-Servers |
| Telnet (unverschlüsselt) | Zieltyp Telnet (`crates/worker-ssh/src/telnet.rs`) | Geräte ohne SSH | Nur bei Zielen, die ausdrücklich als Telnet angelegt sind; die Sitzung weist dauerhaft auf die fehlende Verschlüsselung hin | Ja (Zieltyp nicht verwenden) |
| FTP ohne Verschlüsselung | Dateitransfer (`crates/files`) | Server ohne TLS | Nur bei „Nur einfaches FTP verwenden (unsicher)“ oder wenn der Server bei „Wenn verfügbar …“ kein TLS anbietet (mit Hinweis im Protokoll); Vorgabe ist TLS, wenn verfügbar | Ja („Explizites FTP über TLS erfordern“ oder SFTP) |

## Pflege dieser Datei

Die Prüfung läuft vor jeder Veröffentlichung. Ändert sich das Ergebnis oder kommt ein Verfahren hinzu, wird diese
Datei mit dem Datum der Prüfung angepasst und zusammen mit `Cargo.lock` veröffentlicht.
