# Datenmodell

remotejoe trennt **Zugangsdaten** und **Struktur**:

- Zugangsdaten sind gewöhnliche Einträge einer KeePass-Datei (KDBX 4). Sie bleiben mit
  KeePassXC und anderen KDBX-Programmen nutzbar.
- Struktur, Ziele und Einstellungen stehen im **Index**, einem JSON-Dokument, das verschlüsselt
  in derselben KDBX liegt. Der Index verweist per UUID auf KDBX-Einträge und enthält selbst
  keine Kennwörter.

## Index

Oberste Ebene:

| Feld | Inhalt |
|---|---|
| `portable` | Von den Erweiterungen ausgewählte fachliche Einstellungen und Zuordnungen |
| `archive_entry` | UUID des Kennworteintrags für die lokalen Archive |
| `schema_version` | Datenbankversion (derzeit 16); steigt bei jeder Änderung am Datenmodell |
| `min_program` | Älteste Programmversion, die die Datei öffnen darf (derzeit 0.1.93); beim Lesen dieses Index lehnt ein älteres Programm ihn ab |
| `revision` | Zähler, wird bei jedem Speichern erhöht |
| `root` | Wurzelordner mit dem ganzen Baum |
| `tunnels` | Tunneldefinitionen (SSH-Kette, System; ältere WireGuard-Einträge bleiben lesbar, ohne Funktion) |
| `snmp_devices` | SNMP-Geräte |
| `tasks` | Aufgabendefinitionen |
| `macros` | Makros (Folgen von Schritten) |
| `views` | Ansichten: benannte Auswahl von Zielen; ein Ziel darf in mehreren Ansichten stehen |
| `templates` | Vorlagen je Protokoll (Port, Optionen, Tunnel, Art der Zugangsdaten; eine Standardvorlage je Protokoll); **nie** Kennwörter oder Verweise auf KDBX-Einträge |
| `favorites` | Favoriten (Ziele oder Ordner) in Anzeigereihenfolge |
| `logins` | Anmeldeobjekte: `id`, `name`, `folder`, `entry` (Verweis); an Anmelde-Vorlagen `kind` (Art, z. B. `rdp`, `ssh`): Daran wird die Vorlage erkannt, auch wenn sie umbenannt ist |
| `trusted` | Angenommene Host keys und Zertifikate aller Verbindungsarten, siehe „Angenommene Host keys und Zertifikate“ |

Knoten im Baum (`children`, Feld `kind`):

- **Ordner** (`folder`): `id`, `name`, `settings`, `meta`, `children`. Die Reihenfolge der
  Kinder ist die Anzeigereihenfolge. Vorlagenordner der Erweiterungen tragen `template` (Pfad ihrer ursprünglichen
  Namen); daran werden sie erkannt, auch wenn sie umbenannt sind.
- **Ziel** (`target`): `id`, `name`, `protocol` (`rdp`, `ssh`, `vnc`, `web`, `proxmox`,
  `hyperv`, `psrp`, `telnet`, `serial`, `files`), `host`, optional `port` (sonst Standardport des Protokolls), `options`
  (protokollabhängig, z. B. Zwischenablage-Richtung, Auflösung, Formular-Anmeldung),
  `credential` (Name des benötigten Zugangsdatensatzes, Standard `default`), `settings`, `meta`.
- `options.auto_keys` (RDP und SSH, optional): Tastenfolge nach dem Verbinden mit `enabled`, `script`
  (eine Zeile je Schritt: `Taste <Name oder Ctrl+Alt+T>`, `Text <mit {cred:password|username|domain} oder {cred:Name:feld} für einen benannten Zugangsdatensatz>`,
  `Pause <ms>`, `#` Kommentar), `trigger` (`quiet` oder `delay`), `wait_ms`, `max_ms` und
  `on_reconnect` (`always`, `first_only`, `manual_only`). Die Zugangsdaten stehen nie im Index,
  nur der Platzhalter.
- `options.legacy_algorithms` am SSH-Ziel und je Tunnel-Stufe (`hops[].legacy_algorithms`): ältere SSH-Verfahren
  zusätzlich zulassen; die Option des Ziels gilt auch für die Stufen seines Tunnels.
- `options` bei Dateitransfer (`files`, ab 0.1.81; auch an einem Zugangsweg): `scheme` (`sftp` oder `ftp`),
  `encryption` (nur FTP: `tls_if_available`, `tls_required`, `plain`), `anonymous`, `local_dir`, `remote_dir`,
  `transfer_mode` (`default`, `active`, `passive`), `limit_connections` und `max_connections`, `charset` (`auto`,
  `utf8`, `custom`) und `charset_name`. Vorgabeport 22 (SFTP) bzw. 21 (FTP). Gemerktes der Karten (Verzeichnisse,
  Spalten, offene Warteschlange) liegt nicht im Index, sondern in `daten/dateitransfer-karten.json`.
- `meta` (beide, optional): `description`, `notes`, `fields` (eigene Felder Name → Wert),
  `tasks` und `macros` (zugeordnete Aufgaben und Makros per ID). Keine Geheimnisse.

Namen werden unverändert gespeichert. Auffällige Zeichen (Steuerzeichen, Zeichen ohne Breite,
Richtungswechsel) werden bei der Anzeige als `⟦U+XXXX⟧` markiert, nicht entfernt.

Beispiel (gekürzt, erfundene Daten):

```json
{
  "schema_version": 14,
  "min_program": "0.1.89",
  "revision": 7,
  "root": {
    "id": "6f1c0000-0000-4000-8000-000000000000",
    "name": "",
    "settings": {
      "credentials": {
        "default": { "entry": "0b0b0000-0000-4000-8000-000000000001", "last_title": "Admin allgemein" }
      }
    },
    "children": [
      {
        "kind": "folder",
        "id": "6f1c0000-0000-4000-8000-000000000010",
        "name": "Niederlassung Nord",
        "settings": {
          "credentials": {
            "default": { "entry": "0b0b0000-0000-4000-8000-000000000002", "last_title": "Admin Nord" }
          },
          "overrides": { "default": { "domain": "NORD" } },
          "tunnel": "6f1c0000-0000-4000-8000-0000000000a0"
        },
        "children": [
          { "kind": "target", "id": "6f1c0000-0000-4000-8000-000000000011",
            "name": "srv-01", "protocol": "rdp", "host": "srv-01.example.test" },
          { "kind": "target", "id": "6f1c0000-0000-4000-8000-000000000012",
            "name": "gateway", "protocol": "ssh", "host": "192.0.2.1", "credential": "root",
            "settings": { "tunnel": "none" } }
        ]
      }
    ]
  }
}
```

## Verweise auf Zugangsdaten

- Ein Verweis (`CredentialRef`) enthält die UUID des KDBX-Eintrags (`entry`) und den zuletzt
  bekannten Titel (`last_title`), damit eine Meldung den Eintrag nennen kann, wenn er gelöscht
  wurde („Zugangsdaten fehlen: Eintrag „…“ ist in der KDBX nicht mehr vorhanden“).
- Verweise sind **benannt**: `settings.credentials` bildet Namen (z. B. `default`, `root`,
  `domäne`) auf Einträge ab. Ein Ziel fordert über `credential` einen Namen an.
- Beim Verbinden wird der Eintrag aus der KDBX gelesen: Benutzername, Kennwort, Domäne (aus
  `DOMÄNE\benutzer` oder `benutzer@domäne` abgeleitet), bei SSH ein privater Schlüssel aus einem
  Anhang (`id_*`, `*.key`, `*.pem`).
- Kennwörter werden byte-genau übernommen: nie normalisiert (kein NFC/NFD), nie getrimmt, nie
  umkodiert.
- Einträge, auf die kein Ziel verweist, zeigt die Oberfläche unter „Nicht zugeordnet“; dort
  kann ein Eintrag einem Ziel oder Ordner zugeordnet werden.
- Neue Einträge legt remotejoe in der Gruppe `remotejoe` an und ändert nur Einträge in dieser
  Gruppe. Einträge in anderen Gruppen werden nur gelesen.
- „Mehrere Ziele …“ mit der Art „Benutzername und Kennwort direkt“ legt **einen** neuen Eintrag
  an (Titel = Name des ersten Ziels), auf den alle neu angelegten Ziele verweisen.

## Vererbung

Gesucht wird vom Ziel aus nach oben über alle Elternordner bis zur Wurzel; **der erste Treffer
gewinnt**.

| Einstellung | Regel |
|---|---|
| `credentials` | je Name: der nächstgelegene Ordner bzw. das Ziel, das diesen Namen definiert |
| `overrides` | je Name und Feld (`username`, `domain`): der nächstgelegene Wert; das Kennwort ist nicht überschreibbar |
| `tunnel` | nächstgelegene Angabe; `"none"` schaltet einen geerbten Tunnel ab |
| `psrp_transport` | WinRM (HTTPS/HTTP, Port, Kerberos/NTLM/Basic, Zertifikatsprüfung) oder SSH; nächstgelegene Angabe |
| `snmp` | SNMP-Gerät oder `"none"`; nächstgelegene Angabe |

Zugangsdaten am Knoten (Eigenschaften-Tab, fünf Möglichkeiten):

| Art | Ablage |
|---|---|
| keine | `settings.credentials_off = true`; schneidet die Vererbung ab (auch für Unterobjekte ohne eigene Angabe) |
| vom übergeordneten Ordner | nichts am Knoten |
| direkt (Benutzername und Kennwort) | neuer Eintrag in der KDBX-Gruppe `remotejoe`, Verweis unter `settings.credentials` |
| vorhandener Datensatz | Verweis per UUID unter `settings.credentials` |
| Datensatz nach Name | Ziel: `credential`; Ordner: `settings.credential_name` (gilt für Unterobjekte ohne eigenen Namen) |

Der verlangte Name eines Ziels ist `credential`, sonst der nächstgelegene `credential_name`
eines Ordners, sonst `default`.

Weitere Einstellungen: `clipboard` am Ordner ist die Vorgabe der Zwischenablage-Richtung für
neue Ziele. RDP-Ziele haben in `options` zusätzlich `clipboard_files` (Richtung für Dateien, fehlt = aus),
`clipboard_files_limit` (Bytes je Vorgang, fehlt = 16 MiB, höchstens 256 MiB) und `clipboard_files_dir`
(Ablageordner für empfangene Dateien, fehlt = Datenordner `zwischenablage/<Ziel>`), außerdem `drives_enabled`
(Schalter) und `drives` (Liste `{ name, path }` der Ordnerfreigaben für die Laufwerksumleitung; die Liste bleibt
auch ausgeschaltet erhalten). „Auf Unterobjekte anwenden“ entfernt die eigenen Angaben der Unterobjekte
(Zugangsdaten, Tunnel, PowerShell-Transport, SNMP), damit der Wert des Ordners gilt; bei der
Zwischenablage wird die Richtung an jedem RDP-/VNC-Ziel gesetzt.

Gibt es zu einem Namen keinen Eintrag, meldet die Oberfläche „Kein Zugangsdatensatz … am Ziel
oder in einem Elternordner“. Legt das Ziel keinen Namen fest, fehlt `default` und kommen
mehrere Namen in Frage, fragt die Oberfläche, welcher genommen werden soll, und kann die Wahl
am Ziel merken.

## Ablage in der KDBX

Standard: Datenbank-`CustomData` der KDBX (Teil des verschlüsselten Inhalts):

| Schlüssel | Inhalt |
|---|---|
| `remotejoe.index` | Index als JSON (UTF-8), wenn höchstens 64 KiB groß |
| `remotejoe.index.0`, `.1`, … und `remotejoe.index.chunks` | größerer Index in Blöcken zu 64 KiB und Anzahl der Blöcke |
| `remotejoe.index.sha256` | Prüfsumme über das ganze JSON; stimmt sie nicht, wird der Index nicht geladen |
| `remotejoe.backup.mine`, `remotejoe.backup.theirs` | Sicherung beider Fassungen nach einem Konflikt mit „beide behalten“ |

KeePassXC lässt diese Daten beim Speichern unverändert (geprüft mit KeePassXC 2.7.6).

Seit 0.1.93 wird der Index ausschließlich in der KDBX gespeichert. Bei
`index_storage = "index-file"` übernimmt remotejoe die zugehörige `<name>.rjindex`
beim Öffnen im ursprünglichen Profil. Vorab beide Dateien sichern und die benötigten
Erweiterungen bereitstellen. Die alte Indexdatei bleibt unverändert. Sind zwei alte
Indexstände vorhanden, muss die Zuordnung vorab geklärt werden.

remotejoe speichert die Hauptdatei mit Schema 16, öffnet sie erneut und prüft den
eingebetteten Index. Erst dann entfernt es `index_storage` aus der `config.toml` dieses
Profils. Der Pfad der Hauptdatei und die Sicherungsorte bleiben erhalten. Scheitert
nur die Aktualisierung der TOML, die Datenbank nach Beheben des Schreibfehlers erneut
öffnen. Die unveränderte Importquelle wird erkannt und der Zielbaum nicht erneut importiert.

Die Einstellung gilt für das gesamte Profil. Weitere bisher extern gespeicherte Datenbanken
benötigen für ihren Import ebenfalls die Einstellung und ihre jeweilige Indexdatei.
Nach erfolgreicher Übernahme reicht für den Zielbaum die Hauptdatei. Eine zum Öffnen
benötigte Schlüsseldatei bleibt erforderlich.

**Achtung:** Vor dem Übertragen alle Rechner aktualisieren. In einem anderen Profil
mit externer Indexablage liest 0.1.92 die eingebettete Mindestversion nicht und kann
einen leeren oder veralteten Baum anzeigen. Keine migrierten Dateien damit bearbeiten.

Früheres Format der externen Datei. Aufbau `RJINDEX2` ‖ Verfahren (1 Byte, Argon2id) ‖
Argon2-Version (1 Byte) ‖ Speicher in KiB, Durchläufe, Fäden (je u32) ‖ Salz (32 Bytes) ‖
Nonce (24 Bytes) ‖ Chiffrat; XChaCha20-Poly1305 mit dem ganzen Kopf als zusätzlichen
authentisierten Daten. Der Schlüssel wird mit Argon2id aus dem KDBX-Hauptschlüssel (Kennwort
und Schlüsseldatei) abgeleitet, mit den Argon2-Parametern der KDBX (bei AES-KDF: 64 MiB,
10 Durchläufe, 2 Fäden). Das Salz gilt je Datei, die Nonce ist bei jedem Schreiben neu.
Auch das ältere Format `RJINDEX1` (Schlüssel per HKDF-SHA256) kann importiert werden.

## Datenbankversionen

- Ändert sich das Datenmodell, steigt die Datenbankversion (`schema_version`) – auch bei neuen Feldern.
  Jede gespeicherte Datei trägt die aktuelle Version und in `min_program` die Programmversion, die sie
  eingeführt hat. Ein älteres Programm öffnet und überschreibt die Datei nicht, sondern meldet, welche
  Version nötig ist. Keine Ausnahmen; Erweiterungen dürfen in `min_program` nur eine höhere Version verlangen.
- Erweiterungen nennen beim Zurückschreiben die Datenbankversion, mit der sie gebaut sind. Kennt eine
  Erweiterung nicht die aktuelle, darf sie lesen, aber nichts ändern; remotejoe meldet das und verlangt
  ihre Aktualisierung. Deshalb erscheinen die Erweiterungen zusammen mit jeder neuen Datenbankversion.
- Ältere Versionen werden beim Laden schrittweise migriert (1 → 2: Einstellungen in `settings`, Verweise
  als Objekt statt bloßer UUID; 2 → 3: Vorlagen, Favoriten; 3 → 4: Zugangswege; 4 → 5: Zugangsdaten an
  Zugangswegen; 5 → 6: Mindestversion in jeder Datei; 6 → 7: Bildeinstellungen an VNC-Zielen; 7 → 8: Tastenfolge
  an VNC-Zielen; 8 → 9: Schritt „Klick“ in der Tastenfolge; 9 → 10: „Klick“ in Prozent; 10 → 11 bis 12 → 13:
  Angaben von Erweiterungen an Zielen und Ordnern; 13 → 14: Vorlagenordner mit den Ordnern der Erweiterungen –
  jeweils ohne Änderung vorhandener Daten; 14 → 15: Liste `trusted`, Kennzeichen der Vorlagen; vorhandene Vorlagen
  bekommen ihre Art einmal über den heutigen Namen. 15 → 16 ergänzt die Archivbindung, Geräteart am Ziel und portable Einstellungen).
- Ist die Version neuer als die des Programms und fehlt `min_program` (Dateien bis 0.1.86), wird der Index
  nachsichtig gelesen (unbekannte Felder werden übergangen) und **schreibgeschützt** geöffnet.

## Speichern und gleichzeitige Änderungen

- Geschrieben wird atomar (temporäre Datei, dann Umbenennen) mit Sicherungskopie
  (`<name>.kdbx.bak`) und einer Sperrdatei (`<name>.kdbx.lock`) gegen gleichzeitiges Schreiben.
- Wurde die KDBX seit dem Öffnen von außen geändert (z. B. Synchronisation, KeePassXC), wird
  sie neu eingelesen; eigene Änderungen an Einträgen werden erneut angewandt.
- Hat sich nur auf einer Seite der Index geändert, wird diese Fassung übernommen. Haben sich
  beide Fassungen geändert, fragt die Oberfläche: eigene behalten, fremde laden oder beide
  behalten (eigene wird gespeichert, beide Fassungen zusätzlich gesichert).
- Die Liste `trusted` wird dabei immer eintragsweise zusammengeführt. Nehmen zwei Arbeitsplätze gleichzeitig Schlüssel
  an, bleiben beide Einträge, und es wird nicht gefragt. Haben beide dieselbe Stelle geändert, gilt der später
  angenommene Eintrag.

## Angenommene Host keys und Zertifikate

`trusted[]`, ab Datenbankversion 15 (vorher Dateien je Arbeitsplatz):

| Feld | Inhalt |
|---|---|
| `kind` | Verbindungsart: `ssh` (auch SFTP und Tunnel), `rdp`, `web`, `https` (Erweiterungen, FTPS), `hypervisor`, `vnc`, `allowed` (Server, die ein Gerät selbst anspricht) |
| `host`, `port` | Gegenstelle; bei Mustern und verschlüsselten Namen aus einer OpenSSH-Datei das ganze Feld mit `port` 0 |
| `algorithm`, `fingerprint` | Schlüsselart (Zertifikate: `X.509`) und SHA-256; `fingerprint_md5` nur bei `allowed` |
| `data` | Host key (SSH, Base64) bzw. Zertifikat (RDP, PEM) |
| `accepted`, `manual` | Zeitpunkt; von Hand geändert |
| `target` | nur `web`: Ziel, für das der Eintrag gilt |

Nur das Hauptprogramm schreibt die Liste. Hilfsprozesse bekommen beim Verbinden die Einträge für ihr Ziel und melden ein
Annehmen zurück; übernommen wird nur, wozu der Anwender in dieser Sitzung zugestimmt hat. FreeRDP bekommt je Verbindung
ein eigenes Verzeichnis (`daten/freerdp-sitzungen`), das danach verschwindet. Ist die Schlüsseldatenbank gesperrt oder
nur lesbar, gilt eine Zustimmung nur für die Verbindung.

Beim ersten Entsperren bietet remotejoe an, die Dateien älterer Fassungen zu übernehmen (`known_hosts`, `vnc_certs`,
`https-zertifikate.json`, `proxmox-zertifikate.json`, `freerdp/server`, `web-profile/*/zertifikate.json`). Sie bleiben als
Sicherung liegen und werden danach nicht mehr gelesen; `daten/vertrauen-uebernommen.json` merkt sich das je
Schlüsseldatenbank.

## Weitere Ablagen außerhalb der KDBX

| Datei (Linux / Windows) | Inhalt |
|---|---|
| `~/remotejoe/config.toml` / `%USERPROFILE%\remotejoe\config.toml` (alte Installationen: `~/.config/remotejoe/config.toml` / `%APPDATA%\remotejoe\config.toml`) | Pfad der KDBX, Schlüsseldatei, Fenster, Zeitlimits, `connect_all_parallel` (Vorgabe 4), Sperre nach Leerlauf (`lock_after_idle_mins`, Vorgabe 0 = aus, `disconnect_on_lock` wird nur noch aus älteren Konfigurationen gelesen und hat keine Wirkung), Update-Quelle `[update]` (`source`, `base_url`, `repo`, `token_entry` als Verweis auf einen KDBX-Eintrag, `check_on_start`, Vorgabe aus) |
| `~/remotejoe/daten/` / `%USERPROFILE%\remotejoe\daten\` (alte Installationen: `~/.local/share/remotejoe/` / `%LOCALAPPDATA%\remotejoe\`) | Web-Profile je Ziel (`web-profile/<Ziel-UUID>`), Lizenzen des Terminalservers (`freerdp/licenses`). Dateien mit Host keys und Zertifikaten aus älteren Fassungen bleiben nach der Übernahme als Sicherung liegen |

In diesen Dateien stehen keine Kennwörter.

## SNMP-Geräte

`snmp_devices[]`: `id`, `name`, `host`, `port`, `version` (`v2c`/`v3`), `credential` (Verweis),
bei v3 `auth_proto` (`md5`, `sha1`, `sha256`; Vorgabe `sha1`) und `priv_proto` (`des`, `aes128`,
`none`; Vorgabe `aes128`). Im KDBX-Eintrag: v2c die Community im Kennwortfeld; v3 Benutzername,
Kennwort zur Authentisierung im Kennwortfeld und Kennwort zur Verschlüsselung im geschützten
Feld `SNMP-Verschlüsselung` (fehlt es, gilt das Kennwortfeld für beides).
