<p align="center">
  <img src="assets/logo/remotejoe-512.png" alt="remotejoe" width="220">
</p>

# remotejoe

> **Schlanker, sehr schneller und robuster Verbindungsmanager für Tausende von Zielen – unter Ubuntu, Windows und macOS.**
> RDP, SSH, Telnet, serielle Konsole, VNC, Web, Dateitransfer (SFTP, FTP, FTPS), PowerShell, Proxmox VE und Hyper-V in einem Fenster, Zugangsdaten in einer KeePass-Schlüsseldatenbank.

<p align="center">
  <a href="https://www.johnlose.de/unterstutzung-fur-john-joe-lose/"><img src="docs/knoepfe/danke.svg" alt="Danke sagen an John" width="300"></a>
</p>
<p align="center">
  <a href="docs/INSTALLATION.md#installation-windows"><img src="docs/knoepfe/windows.svg" alt="Auf Windows installieren" width="260"></a>
  &nbsp;
  <a href="docs/INSTALLATION.md#installation-linux-ubuntu"><img src="docs/knoepfe/ubuntu.svg" alt="Auf Ubuntu installieren" width="260"></a>
</p>
<p align="center">
  <a href="docs/INSTALLATION.md#installation-macos">Auf macOS installieren (erste Fassung, Apple-Chip)</a>
</p>

Das [Handbuch](docs/handbuch/de_remotejoe.pdf) erklärt die Bedienung Schritt für Schritt.

remotejoe bündelt alle Fernzugänge in einem schlanken, schnellen Programm:

- **Robust:** Jede Sitzung läuft in einem eigenen, überwachten Prozess mit eigener Speichergrenze.
  Stürzt eine Verbindung ab oder hängt sie, bleiben das Hauptfenster und alle anderen Sitzungen
  unberührt. Nach Standby oder Netzabbruch baut remotejoe die Verbindungen selbst wieder auf.
- **Extrem schnell, schlanker Quelltext:** Rust und natives Qt 6 – kein Electron, keine
  Laufzeitumgebung. Das Hauptfenster lädt schnell, auch mit Hunderten von Einträgen im Baum.
- **Kompakt:** Die Tabs stehen in der Titelzeile, das Menü hinter einem Knopf, und der Baum lässt sich
  einklappen (F9) – fast die ganze Fensterfläche gehört der Sitzung. Beim Start ist der Baum ausgeklappt.

## Dokumentation

- [`docs/handbuch/de_remotejoe.pdf`](docs/handbuch/de_remotejoe.pdf) – Handbuch: Bedienung Schritt für Schritt
- [`docs/UPDATE.md`](docs/UPDATE.md) – Updates: Quelle einstellen, Pakete packen, signieren und veröffentlichen
- [`docs/ARCHITEKTUR.md`](docs/ARCHITEKTUR.md) – Aufbau: Bausteine, Prozessmodell, Zusammenspiel der Prozesse, Oberfläche
- [`docs/DATENMODELL.md`](docs/DATENMODELL.md) – Datenmodell: Index, Verweise auf Zugangsdaten, Vererbung, Ablage in der KDBX
- [`docs/INSTALLATION.md`](docs/INSTALLATION.md) – Installation unter Ubuntu, Windows und macOS, Zertifikat des Herausgebers
- [`docs/BAUEN.md`](docs/BAUEN.md) – remotejoe unter Ubuntu und Windows bauen
- [`docs/DATENSCHUTZ.md`](docs/DATENSCHUTZ.md) – Datenschutz und Netzwerkzugriffe
- [`docs/MCP.md`](docs/MCP.md) – Claude-Anbindung (MCP): remotejoe als Werkzeug für Claude Desktop
- [`docs/EINSTELLUNGEN.md`](docs/EINSTELLUNGEN.md) – alle Einstellungen (Extras → Einstellungen) mit Vorgaben und Wirkung
- [`docs/TASTATUR.md`](docs/TASTATUR.md) – Tastatur in RDP-Sitzungen, administrativer Tastaturmodus für Fenster „als Administrator“
- [`docs/POWERSHELL-REMOTING.md`](docs/POWERSHELL-REMOTING.md) – Hyper-V und PowerShell-Remoting: PowerShell 7, Transporte WinRM und SSH, Host einrichten, Anmeldung per Schlüssel
- [`docs/ZIELE-EINRICHTEN.md`](docs/ZIELE-EINRICHTEN.md) – Windows-Ziele für RDP und PowerShell-Remoting einrichten (mit Skripten unter [`tools/ziel-einrichten/`](tools/ziel-einrichten/))
- [`THIRD_PARTY.md`](THIRD_PARTY.md) – verwendete Bibliotheken Dritter mit Lizenzen
- [`SECURITY.md`](SECURITY.md) – Sicherheitslücken vertraulich melden

> [!WARNING]
> * **Keine Unterstützung zugesagt:** Pull Requests werden nicht bearbeitet, Feature-Wünsche nicht zugesagt. Fehler und Wünsche können als [Issue](https://github.com/joeMJ/remotejoe/issues) gemeldet werden – es kann aber dauern, bis ein Issue bearbeitet wird.
> * **Keine Garantie, Haftung:** Das Programm wird unentgeltlich als Privatprojekt „wie besehen“ bereitgestellt. Es besteht kein Anspruch auf Verfügbarkeit, Fehlerfreiheit, Aktualisierungen oder Support. Für Schäden aus der Nutzung hafte ich nur bei Vorsatz, grober Fahrlässigkeit sowie bei Verletzung von Leben, Körper oder Gesundheit; im Übrigen nur nach den gesetzlichen Vorschriften.
> * **Eigene Umgebung:** Entwickelt und getestet nur auf meinen eigenen Ubuntu-Rechnern (zuletzt 26.04). Auf anderen Systemen kann es fehlschlagen. Die Windows-Fassung ist neu (Windows 10 und 11), die macOS-Fassung eine erste Fassung.
> * **Zugangsdaten & Netzwerk:** Das Programm läuft mit den Rechten deines Benutzerkontos, öffnet Verbindungen zu den Zielen, die du einträgst, und verwaltet Zugangsdaten in einer KeePass-Datei (KDBX). Für die Update-Prüfung ruft es die Veröffentlichungen dieses Repositorys auf GitHub ab. **Lies den Code, bevor du ihn installierst.**
> * **Keine Updates zugesichert:** Es kann jederzeit ohne Ankündigung Änderungen, Brüche oder die Löschung des Repos geben.
>
> *Provided as-is. No guaranteed support, no warranty. Issues are welcome, but it may take a while until they are handled.*

<p align="center">
  <img src="docs/screenshots/hauptfenster-hell.png" alt="Hauptfenster: Baum mit Ordnern und Zielen links, Terminal-Sitzung im Tab rechts" width="760">
  <br>
  <em>Hauptfenster (helles Farbschema, Demo-Daten)</em>
  <br><br>
  <img src="docs/screenshots/hauptfenster-dunkel.png" alt="Hauptfenster im Farbschema Catppuccin Macchiato" width="760">
  <br>
  <em>Hauptfenster (Catppuccin Macchiato, Demo-Daten)</em>
  <br><br>
  <img src="docs/screenshots/hauptfenster-kompakt-ohne-baum.png" alt="Hauptfenster mit eingeklapptem Baum" width="760">
  <br>
  <em>Mit eingeklapptem Baum (F9)</em>
</p>

---

## Plattform-Übersicht

| Plattform | Status | Hinweis |
| :--- | :--- | :--- |
| **Linux (Ubuntu 24.04 / 26.04)** | Aktiv | Rust + Qt 6, eigener Prozess je Sitzung; Installation im Benutzerkonto ([Installation](docs/INSTALLATION.md#installation-linux-ubuntu)); Pakete für 26.04 und für 24.04 (eigenes Paket mit Qt 6.4) |
| **Windows 10/11** | Aktiv, benötigt Hilfe von Euch beim Testen | MSI pro Benutzer ohne Administratorrechte ([Installation](docs/INSTALLATION.md#installation-windows)); Web-Ziele im Tab über WebView2 |
| **macOS (Apple-Chip, 27.2 oder neuer)** | Erste Fassung | `.dmg`, ad hoc signiert, nicht von Apple beglaubigt ([Installation](docs/INSTALLATION.md#installation-macos)); Updates werden nur angezeigt, nicht eingespielt |

---

## Installation

Die vollständige Anleitung steht in [`docs/INSTALLATION.md`](docs/INSTALLATION.md).

- **Ubuntu 26.04 / 24.04:** im eigenen Benutzerkonto, ohne `sudo` für das Programm –
  [Installation (Linux, Ubuntu)](docs/INSTALLATION.md#installation-linux-ubuntu):

  ```bash
  curl -fsSL https://raw.githubusercontent.com/joeMJ/remotejoe/main/install.sh | bash
  ```

- **Windows 10/11:** MSI pro Benutzer ohne Administratorrechte –
  [Installation (Windows)](docs/INSTALLATION.md#installation-windows).

- **macOS (Apple-Chip):** `.dmg`, nicht von Apple beglaubigt, erster Start mit einem Handgriff –
  [Installation (macOS)](docs/INSTALLATION.md#installation-macos).

> [!WARNING]
> **Windows: mit Fehlern rechnen (Expect Issues).** Ich teste selbst hauptsächlich unter Ubuntu; die Windows-Fassung
> wird seltener und nicht an allen Zielarten geprüft. Rückmeldungen und Tests unter Windows helfen sehr – bitte als
> [Issue](https://github.com/joeMJ/remotejoe/issues) melden.

> [!IMPORTANT]
> **Windows: vor der ersten Installation das Zertifikat des Herausgebers eintragen.** Die MSI ist mit einem selbst
> ausgestellten Zertifikat signiert; ohne eingetragenes Zertifikat meldet Windows einen „unbekannten Herausgeber“.
> Befehl, Fingerabdruck und Erklärung: [Zertifikat des Herausgebers](docs/INSTALLATION.md#zertifikat-des-herausgebers).

---

## Was das Programm kann

- **Baum links, Sitzungen rechts:** Ordner und Ziele in fester Reihenfolge, Suche über Namen
  und Hosts (Strg+F; in Sitzungen geht Strg+F standardmäßig an das Ziel, einstellbar unter Einstellungen → Tastatur).
  Sitzungen in Tabs, gekachelt (1×2, 2×2, frei) oder als eigenes Fenster.
- **Objektübersicht beim Einfachklick:** Name, Kurzzeile und „Verbinden“; angebotene Dienste als Plaketten
  (TCP 22, 23, 53, 80, 443, 3389, 4343, 5900, 5985, 5986, 8006 und der Port des Ziels); Kennzahlen (CPUs, Speicher,
  IP, MAC, Rechnername, System) mit Quelle und Zeitpunkt, von Hand korrigierbar, neue abweichende Werte zum Übernehmen;
  Notizen des Ziels; Ping und Traceroute. Ohne Anmeldung kommen Adresse, MAC (im selben Netz) und – bei RDP mit NLA –
  der Rechnername; **Inventar abfragen** liest den Rest mit den Zugangsdaten des Ziels (Linux über SSH,
  Windows über PowerShell per OpenSSH bzw. WinRM). Bei unbekanntem oder geändertem SSH-Host-Schlüssel fragt remotejoe nach.
  Die Einstellung „Bei Schlüsselfehlern trotzdem fortfahren“ erlaubt die einzelne Verbindung mit Warnung, ohne den Schlüssel zu speichern. Gäste von Proxmox und Hyper-V zeigen ihr Inventar vom Hypervisor. Das Inventar liegt
  als Datei im Datenordner (`inventar/`), nicht in der Schlüsseldatenbank.
  Ob sich das Inventar an einem Ziel anmelden darf, ist je Ziel bzw. Ordner einstellbar („Abfragen erlaubt“ in der
  Übersicht, Eigenschaften → Allgemein → Inventar). Web-Ziele sind ohne eigene Festlegung aus; ein „an“ am Ordner
  schaltet sie nicht ein.
- **Ordnerübersicht beim Einfachklick auf einen Ordner:** die Elemente direkt im Ordner als Tabelle mit Typ (Symbol wie
  im Baum), Name, Adresse und den Werten aus dem gespeicherten Inventar (Version, System, CPUs, Speicher, Laufzeit,
  Seriennummer, MAC, Stand). Unterordner stehen am Ende. Suchfeld, sortier- und kopierbar; ein Klick öffnet die
  Übersicht des Elements, ein Doppelklick verbindet wie im Baum. Abgefragt wird dabei nichts.
- **Masseninventar:** Rechtsklick auf einen Ordner oder eine Auswahl → **Inventar für alle Ziele abfragen …** fragt
  alle Ziele darin ab, bis zu acht gleichzeitig, mit Fortschritt, Ergebnis je Ziel und „Fehlgeschlagene wiederholen“.
  Ziele mit abgeschaltetem Inventar werden übersprungen.
- **Zugangsdaten prüfen:** Rechtsklick auf einen Ordner oder eine Auswahl → **Zugangsdaten prüfen …** meldet sich je
  Ziel und Zugangsweg nur an und trennt sofort (SSH, RDP nur NLA, PowerShell/Hyper-V, Proxmox, VNC; Web ist nicht
  prüfbar). Ziele mit denselben Zugangsdaten kommen nacheinander, und nach einer Ablehnung wird mit diesen Zugangsdaten
  nichts weiter versucht, damit kein Konto gesperrt wird. Unbekannte Zertifikate werden nicht angenommen (außer mit
  „Bei Schlüsselfehlern trotzdem fortfahren“). Übersicht mit
  „Nur Fehler“, „Fehlgeschlagene wiederholen“ und „Zugangsdaten bearbeiten“.
- **Gleiche Zugangsdaten zusammenführen** (Extras bzw. Kontextmenü): findet gleiche, direkt hinterlegte Zugangsdaten an
  mehreren Zielen und stellt sie auf ein neues oder ein vorhandenes Anmeldeobjekt mit denselben Daten um.
- **Verwaiste KDBX-Einträge prüfen** (Extras): Einträge der Gruppe `remotejoe`, auf die nichts mehr verweist; markierte
  wandern in den Papierkorb der Schlüsseldatenbank (rückgängig machbar, endgültig gelöscht wird nichts).
- **Startzustand des Baums:** Kontextmenü **Aufklappzustand als Start speichern** – so öffnet der Baum bei jedem Start
  (je Schlüsseldatenbank); **Startzustand zurücksetzen** stellt die Vorgabe wieder her.
- **Claude-Anbindung (MCP, zuschaltbar):** Claude Desktop kann remotejoe abfragen – Ziele, gespeichertes Inventar,
  Abgleich mit externen Listen – nur für freigegebene Ordner und ohne je Zugangsdaten zu sehen;
  Aktionen nur mit freigegebenem Anmeldeobjekt und nach Freigabe je Aktion. Siehe [`docs/MCP.md`](docs/MCP.md).
- **Zugangswege:** Ein Ziel kann neben dem Hauptweg weitere Wege haben (z. B. SSH und die Web-Oberfläche auf
  4343), jeder mit eigenem Protokoll, Adresse, Port, Optionen und Zugangsdaten (die des Ziels, ein Anmeldeobjekt,
  eigene Zugangsdaten direkt am Weg oder keine). Die Optionen gelten je Weg: bei RDP Grafikkanal, Größe, Tastatur,
  Zwischenablage und Zertifikat, bei SSH Terminaltyp, Keepalive und ältere Verfahren, bei VNC Zwischenablage und
  Nur-Ansehen, bei Web die Anmeldefelder und das Zertifikat; sie werden beim Speichern geprüft.
  Die Übersicht zeigt je Weg einen Knopf; welcher Weg beim Doppelklick öffnet, ist wählbar. „Vorschlagen“
  übernimmt die in der Übersicht gefundenen Dienste.
- **Gleiche Adressen zusammenfassen:** Rechtsklick auf einen Ordner oder eine Auswahl → **Gleiche Adressen
  zusammenfassen …** zeigt die Ziele mit gleicher Adresse (bei Web-Zielen der Rechner aus der URL) als Gruppen. Je
  Gruppe lassen sich Hauptziel, Name und die beteiligten Ziele wählen; die übrigen Ziele werden Zugangswege des
  Hauptziels, abweichende Zugangsdaten bekommt der Weg als eigene Zugangsdaten (derselbe KDBX-Eintrag). Ordner bleiben
  unberührt, der ganze Schritt lässt sich rückgängig machen. Mehrere markierte Ziele lassen sich über **Zu einem Ziel
  zusammenfassen …** auch mit verschiedenen Adressen zusammenfassen (z. B. Hyper-V-Host, RDP und iLO); ein Hypervisor
  wird dabei als Hauptziel vorgeschlagen, damit die Gästeliste erhalten bleibt.

<p align="center">
  <img src="docs/screenshots/zusammenfassen.png" alt="Gleiche Adressen zusammenfassen: Gruppe mit Hauptziel und zwei künftigen Zugangswegen" width="760">
</p>

- **RDP** mit Zwischenablage (Text in beide Richtungen; Dateien in beide Richtungen, je Ziel zuschaltbar und mit
  Dateilimit je Vorgang, Vorgabe 16 MiB, höchstens 256 MiB – größere Vorgänge werden abgelehnt), Ordnerfreigaben
  (Laufwerksumleitung, je Ziel unter Eigenschaften → Freigaben; im Server als „Name auf Rechner“), NLA und Grafikkanal
  (GFX, Vorgabe „Immer an“; ohne ihn überträgt z. B. Windows 11 das Bild sehr träge).
- **SSH** mit Terminal, Zwischenablage (geschütztes Einfügen; OSC 52: Schreiben erlaubt, Lesen nur nach Nachfrage),
  Host-Schlüssel-Prüfung im OpenSSH-Format, Schlüssel aus KDBX-Anhängen. Das Mausrad blättert im
  Rücklauf (einstellbar bis 200 000 Zeilen). Für alte Geräte lässt sich je Ziel „Unsichere ältere
  SSH-Verfahren zulassen“ einschalten (SHA-1-Schlüsselaustausch, CBC, HMAC-SHA1, DSA).
- **VNC** (eigene Umsetzung) mit TLS (VeNCrypt), Zertifikatsprüfung per Fingerabdruck und
  UTF-8-Zwischenablage.
- **Web** im Tab wie RDP und VNC, auch gekachelt: Die Seite wird im Worker ohne eigenes
  Fenster gerendert (WebKitGTK); Zurück, Vor, Neu laden in der Kopfzeile, Seitentitel als
  Tab-Titel (bei einem Zugangsweg „Ziel – Weg“), Zwischenablage über das Hauptprogramm, eigenes Browserprofil je Ziel und
  automatische Formular-Anmeldung mit „Felder erkennen“ (auch bei Seiten, die ihr Formular erst nach
  dem Laden aufbauen). Anmeldung und Seitenwechsel werden je Ziel mit Zeiten protokolliert
  (`protokoll.log` im Profilordner, ohne Eingaben). Unter Windows über WebView2 (Microsoft Edge).
- **PowerShell-Remoting** (WinRM oder SSH) über ein lokal installiertes PowerShell 7; Einrichtung siehe
  [`docs/POWERSHELL-REMOTING.md`](docs/POWERSHELL-REMOTING.md).
- **Proxmox VE und Hyper-V:** Ziele im Baum aufklappen, Gäste starten, herunterfahren, neu
  starten, ausschalten und deren Konsole öffnen. Die Gäste lädt erst der Pfeil im Baum; ein Doppelklick lädt sie nur,
  wenn er den Hauptweg (Hyper-V bzw. Proxmox) öffnet.
- **Dateitransfer** (SFTP, FTP, FTPS) als Zieltyp oder als Zugangsweg: Karte mit lokaler und entfernter Seite,
  Warteschlange, Verzeichnisvergleich, Ansehen und Bearbeiten von Dateien, Dateiberechtigungen.
- **Telnet** für Geräte ohne SSH (unverschlüsselt, die Sitzung weist dauerhaft darauf hin) und **serielle Konsole**.
- **Aufgaben:** Aktualisierungen prüfen und einspielen (apt über SSH, Windows Update über
  PowerShell), als „Patchday“ für viele Ziele parallel.
- **SNMP-Ampel** am Baum (CPU, Speicher, Schnittstellen) mit Verlauf.
- **Import exportierter Dateien** anderer Verbindungsmanager (Dateiformate `.rdm`, `.rtsz`, `.rtsx`, JSON, CSV)
  und eigener remotejoe-Exporte. Eine CSV-Datei mit Kennwörtern enthält diese im Klartext: Sie werden nur in die
  Schlüsseldatenbank übernommen, der Import weist darauf hin, die Datei danach sicher zu löschen.
- **Bearbeiten im Hauptfenster:** Ordner und Ziele anlegen, ändern, verschieben, duplizieren
  und löschen im Eigenschaften-Tab, Vorlagen je Zieltyp, Favoriten, Ansichten (z. B.
  „Patchday“), „Auf Unterobjekte anwenden“, Rückgängig. Die Einstellungen zeigen links die Bereiche mit Kurzfassung
  und Plakette (geerbt, am Ziel bzw. Ordner, geändert), rechts den gewählten Bereich; Speichern und Verwerfen
  schließen den Tab.
- **Mehrere Ziele auf einmal anlegen:** ein Host pro Zeile (bis 500), Namensmuster mit
  `{host}` und `{nr}`, Vorlage und Zugangsdaten, Vorschau mit Hinweisen je Zeile; alles als eine
  rückgängig machbare Aktion.
- **Entsperren mit dem Schlüsselbund (optional, Standard aus):** An der Entsperrmaske lässt sich das
  Hauptkennwort im Schlüsselbund des Systems merken (Linux: Secret Service/GNOME-Schlüsselbund, Windows:
  Anmeldeinformationsverwaltung). Danach entsperrt der Programmstart damit; nach „Sperren“ oder Leerlauf ist das
  Kennwort wieder nötig. Wer das Benutzerkonto entsperrt hat, kommt so an die Datenbank. Entfernen: Datei →
  „Gemerktes Hauptkennwort aus dem Schlüsselbund entfernen“.
- **Export (Datei → Exportieren …):** Ordner, Ziele und Optionen als **JSON** (remotejoe, wieder importierbar) oder als
  **CSV** (gängiges Spaltenformat für Verbindungslisten), für den ganzen Baum oder die Auswahl. Benutzername und Domäne gehören dazu, Kennwörter nur
  auf Wunsch; JSON mit Kennwörtern gibt es nur in einem **verschlüsselten ZIP** (AES-256, öffnen mit 7-Zip oder
  WinZip), das Kennwort dafür vergibst du beim Export. AES-256 ist nur so sicher wie dieses Kennwort; ein Export
  mit Kennwörtern enthält immer sensible Daten und gehört nicht in Mail oder Cloud ohne weiteren Schutz. Die Datei ist nur für dein Konto lesbar. Der Import liest
  JSON, CSV und ZIP und fragt bei einem verschlüsselten ZIP nach dem Kennwort.
- **Zugangsdaten kopieren:** Im Kontextmenü eines Ziels „Benutzernamen kopieren“ und „Kennwort kopieren“
  (Eintrag als „geheim“ markiert, die Zwischenablage wird nach 30 s geleert; Frist unter Extras).
- **Eigene Titelleiste** mit Logo, Name und Version, **Darstellung** (System hell/dunkel oder eigene
  Paletten, Fokusrahmen abschaltbar) und **Über**-Dialog; die Fenstergröße wird beim Beenden gemerkt,
  und bei ungespeicherten Änderungen fragt das Programm nach.
- **Keine Dialogfenster:** Rückfragen, Hinweise und Fehlermeldungen erscheinen als Leiste im
  Tab oder im Hauptfenster; Import-Vorschau und Patchday sind Tabs.
- **Updates** aus den Veröffentlichungen dieses Repositorys auf GitHub:
  Hilfe → Nach Updates suchen …; Pakete sind mit Ed25519 signiert und werden vor der
  Installation geprüft (siehe [`docs/UPDATE.md`](docs/UPDATE.md)).
- **Alle im Ordner verbinden**, neu verbinden oder trennen (gestaffelt, höchstens 4
  gleichzeitig).
- **Sperre nach Leerlauf** (Vorgabe aus) und Sperren von Hand trennen die Sitzungen.
  Nach dem Entsperren wählen Sie im gewünschten Tab **Neu verbinden**.
- Jede Verbindung läuft in einem eigenen Prozess: Absturz oder Hänger einer Sitzung betrifft
  die anderen nicht.

## Das Hybridmodell: KDBX und Index

remotejoe trennt Zugangsdaten und Struktur:

1. **Zugangsdaten** sind ganz normale Einträge in der KDBX (Titel, Benutzer, Kennwort,
   Anhänge). Man pflegt sie wie gewohnt, auch mit KeePassXC.
2. **Struktur und Einstellungen** (Ordner, Ziele, Protokolloptionen, Aufgaben) stehen
   im **Index**. Der Index liegt verschlüsselt in derselben KDBX-Datei (als interne
   Zusatzdaten, KeePassXC lässt ihn unverändert) und verweist per UUID auf die Einträge.
3. **Vererbung:** Ein Zugangsdatensatz oder der PowerShell-Transport, der an einem
   Ordner hinterlegt ist, gilt für alle Ziele darunter, bis ein Unterordner oder das Ziel etwas
   anderes festlegt. Zugangsdatensätze haben Namen (`default`, `root`, …); ein Ziel kann einen
   bestimmten Namen verlangen. Benutzername und Domäne lassen sich je Ordner überschreiben,
   das Kennwort nicht.

Es gibt also nur eine Datei zum Sichern und Synchronisieren. Wird die KDBX gleichzeitig an
anderer Stelle geändert, führt remotejoe beim Speichern zusammen und fragt nur, wenn beide
Seiten den Index geändert haben. Einzelheiten: [`docs/DATENMODELL.md`](docs/DATENMODELL.md).

### Sicherungen der KDBX

Nach jedem Speichern legt remotejoe eine Kopie der KDBX im Ordner `Sicherungen` neben der Datei ab
(`<name>-JJJJMMTT-HHMMSS.kdbx`, dazu ein eigener Index `.rjindex`, falls vorhanden). Es bleiben die neuesten 10 und
zusätzlich die erste Sicherung jedes der letzten 7 Tage. Vor jedem Update entsteht eine eigene Sicherung
`<name>-vor-update-<Version>-…`; davon bleiben die letzten 3. Wahlweise sichert remotejoe zusätzlich an einen zweiten Ort,
z. B. auf ein NAS. Ist er nicht erreichbar, wird trotzdem gespeichert, und die Statuszeile meldet es. Alles lässt sich
unter **Extras → Einstellungen → Sicherung** einstellen, dort gibt es auch „Jetzt sichern“. Ab Werk ist die Sicherung an.

Gesichert wird die verschlüsselte Datei, wie sie auf der Platte liegt: Kennwort und Schlüsseldatei bleiben dieselben, eine
Sicherung öffnet man wie die KDBX selbst (auch mit KeePassXC). Eine Schlüsseldatei wird bewusst nicht mitgesichert; sie
gehört an einen anderen Ort als die Sicherungen. Aufgeräumt werden nur Dateien nach dem eigenen Namensmuster.

Kennwörter werden byte-genau verwendet (nie normalisiert, getrimmt oder umkodiert) und nie über
die Zwischenablage in ein Ziel gebracht. Protokolle enthalten nur Fehler und
Verbindungsereignisse, keine Kennwörter, Eingaben oder Inhalte der Zwischenablage.

## Bedienung

1. Programm starten: `remotejoe`. Beim ersten Start fragt die Abdeckung des Hauptfensters nach der
   **Schlüsseldatenbank** (eine KeePass-Datei mit Ihren Zugangsdaten): **Vorhandene öffnen** oder **Datei →
   Neue Schlüsseldatenbank anlegen …** (Datei, Hauptkennwort mit Wiederholung, auf Wunsch eine Schlüsseldatei).
   Der Pfad wird gemerkt.
2. Struktur anlegen: im Baum **Hinzufügen** (Kontextmenü, Menü „Bearbeiten“ oder Strg+N):
   Ordner, RDP, SSH, VNC, Web, Proxmox, Hyper-V, PowerShell, Telnet, Konsole (seriell), Dateitransfer, Aufgabe,
   Makro oder aus einer
   Vorlage. Das neue Objekt öffnet seinen **Eigenschaften-Tab** (später über F4, Alt+Eingabe oder das Kontextmenü „Eigenschaften“; der Doppelklick auf ein Ziel verbindet):
   Allgemein, Verbindung, Zugangsdaten, Aufgaben und Makros, Zwischenablage,
   Organisation, Übergeordneter Ordner; **Speichern** im Tab.
   Oder **Datei → Importieren …** (exportierte Dateien anderer Verbindungsmanager oder remotejoe-Export) mit Vorschau.
3. Zugangsdaten je Ordner oder Ziel: keine, vom übergeordneten Ordner, **Anmeldung**, Benutzername und
   Kennwort direkt (neuer Eintrag in der Gruppe `remotejoe` der Schlüsseldatenbank) oder Datensatz nach Name.
   Der Tab zeigt, woher der wirksame Wert kommt.
   **Anmeldungen** sind wiederverwendbare Zugangsdaten: Sie stehen als eigene Objekte (Schlüsselsymbol) in einem
   Ordner des Baums (**Hinzufügen → Anmeldung** oder „Neue Anmeldung …“ unter Zugangsdaten). Beliebig viele Ordner
   und Ziele können dieselbe Anmeldung verwenden; ändert man Benutzername oder Kennwort an der Anmeldung, gilt das
   sofort für alle. Das Kennwort liegt in der Schlüsseldatenbank. Frühere Verweise auf einen „vorhandenen Datensatz“
   werden beim Entsperren automatisch in Anmeldungen übernommen. Anmeldungen lassen sich wie Ziele in einen anderen
   Ordner oder an eine andere Stelle verschieben: Ziehen und Ablegen, Alt+↑/↓ oder Strg+Umschalt+M.
4. Verbinden: Eingabetaste auf einem Ziel oder Kontextmenü **Verbinden**; für einen Ordner
   **Alle im Ordner verbinden**. Fehlt ein Eintrag oder kommen mehrere in Frage, fragt das
   Programm nach.
5. **Bearbeiten → Hinzufügen → Mehrere Ziele …** öffnet einen Tab: Hosts einfügen (ein Host
   pro Zeile, `#` für Kommentare), Vorschau prüfen, Strg+Eingabe legt an; Zeilen mit Fehlern
   bleiben im Feld stehen.
   Baum per Tastatur: F2 umbenennen, Entf löschen, Strg+D duplizieren, Strg+Umschalt+M
   verschieben (auch Ziehen und Ablegen, Alt+↑/↓), Strg+B Favorit, Strg+Z rückgängig.
   Suche über dem Baum (Strg+F): öffnet nur die Ordner auf dem Weg zu Treffern; nach dem Leeren kommt der
   Aufklappzustand von vorher zurück. Ab wie vielen Zeichen, beim Tippen oder erst mit Enter und die Wartezeit sind
   einstellbar (Einstellungen → Darstellung → Suche im Zielbaum). **Alle zuklappen** (Knopf in der Kopfzeile „Ziele“)
   klappt den ganzen Baum zu; Rechtsklick in den Baum → **Aufklappzustand als Start speichern** legt fest, was beim
   Start offen ist. Rechtsklick auf einen Tab: abtrennen, Anordnung, **Tab schließen**, **Alle Tabs schließen**.
   **Hilfe → Neuigkeiten** zeigt die Releasenotes.
6. Rückfragen zu unbekannten Host-Schlüsseln und Zertifikaten erscheinen als Leiste im Tab der
   Sitzung mit Schlüsseltyp und vollständigem Fingerabdruck; Standard ist „Ablehnen“, ohne
   Antwort wird nach 120 s abgelehnt. Ein geänderter Schlüssel wird deutlich gewarnt (alter und
   neuer Fingerabdruck) und lässt sich erst nach ausdrücklicher Bestätigung annehmen. Die
   Liste bekannter SSH-Host-Schlüssel (`known_hosts`) hat das Format von OpenSSH.
7. Kontextmenü **Aufgaben → Aktualisierungen prüfen** startet den Patchday für die gewählten
   Ziele (zuerst als Trockenlauf).
8. **Datei → Speichern** schreibt Schlüsseldatenbank und Index (atomar, mit Sicherungskopie `.bak`); hat
   jemand die Schlüsseldatenbank inzwischen geändert, fragt eine Leiste: eigene, fremde oder beide behalten.
   **Datei → Sperren** (Strg+L) sperrt auch bei einem Speicherfehler. In diesem Fall bleiben die
   ungespeicherte Datenbank und das Hauptkennwort bis zum Entsperren im Arbeitsspeicher.
   Prüfen Sie danach, ob das Speichern gelingt. **Bekannte Einschränkung:** Laufende
   Aktualisierungsprüfungen und Installationen auf Zielrechnern können ihre Verbindung behalten.
   **Extras → Einstellungen**, Bereich „Sperre und
   Zwischenablage“, schaltet das automatische Sperren ein und legt fest, wann ein kopiertes Kennwort aus der
   Zwischenablage verschwindet. Alle Einstellungen im Überblick: [docs/EINSTELLUNGEN.md](docs/EINSTELLUNGEN.md).

9. **Fußzeile:** zeigt für die vordere Sitzung den Verbindungstyp, das Ziel, seit wann und als wer
   Sie verbunden sind.
10. **Terminal:** **Extras → Einstellungen → Terminal** (auch direkt über Extras → Terminal …; Schrift, Größe, Farbschema mit Catppuccin und weiteren
    Schemata, eigene Farben, Größe des Rücklaufs); das Mausrad blättert im Rücklauf (3 Zeilen je
    Raste, Umschalt + Bild↑/↓ seitenweise; bei `less`/`top` senden sie Pfeiltasten), Strg + Mausrad
    ändert die Schriftgröße direkt im Terminal. Kopieren und Einfügen: Rechtsklick-Menü, Strg+Einfg und
    Umschalt+Einfg (auch Strg+Umschalt+C/V), Doppelklick wählt ein Wort, Dreifachklick die Zeile; markierter
    Text geht auf Wunsch sofort in die Zwischenablage, mehrzeiliges Einfügen fragt nach (beides einstellbar).
    Die Auswahl reicht auch über den sichtbaren Bereich hinaus: beim Ziehen über den oberen oder unteren Rand
    rollt das Terminal mit, beim Blättern bleibt sie stehen, Umschalt+Klick erweitert sie.
11. **Makros** (SSH): Im Baum liegt das Fach **Makros**; Makros werden Zielen oder Ordnern
    zugeordnet (vererbt). In der Kopfzeile jeder SSH-Sitzung legt **Makro anlegen** ein Makro für
    dieses Ziel an, **Makro ausführen ▾** startet eines der zugeordneten. Schritte sind „Senden“
    und „Warten auf“ (Text oder regulärer Ausdruck, Zeitlimit, Fehlermuster); das Kennwort kommt
    als Platzhalter aus den Zugangsdaten der Sitzung und steht nie im Protokoll.
    **Tastenfolge nach dem Verbinden** (RDP und SSH, je Ziel unter Verbindung → „Nach dem Verbinden“):
    eine Zeile je Schritt – `Taste Enter`, `Text {cred:password}`, `Pause 500` –, zum Beispiel für die
    zweite Anmeldung am Ubuntu-Desktop nach dem Verbinden; hat die Sitzung ein anderes Kennwort, legt
    man dafür einen zweiten benannten Zugangsdatensatz an und schreibt `Text {cred:Name:password}`. Auslöser ist eine feste Wartezeit oder „Bild
    bzw. Ausgabe wird ruhig“; wählbar ist auch, ob beim Neuverbinden erneut gesendet wird. Die Folge
    läuft nur, wenn man sie am Ziel einschaltet, das Kennwort wird getippt (nicht kopiert) und nie
    protokolliert, **Esc** bricht sie ab.

12. **Hilfe** enthält „Nach Updates suchen …“, „Hilfe“ (diese Anleitung auf GitHub), „Fehler melden / Wunsch …“
    (siehe [Fehler melden und Wünsche](#fehler-melden-und-wünsche)) und „Über remotejoe …“.
13. **Einstellungen:** Alle Programmeinstellungen stehen gesammelt unter **Extras → Einstellungen**, aufgebaut
    wie die Einstellungen eines Ziels: links die Bereiche mit Kurzfassung (Sicherheit, Tastatur,
    Terminal, Darstellung, SNMP-Geräte), rechts der gewählte Bereich. Änderungen gelten sofort und werden
    gespeichert. Die einzelnen Einträge im Menü Extras öffnen den Reiter gleich beim passenden Bereich.
    Unter **Sicherheit** stehen Sperre nach Leerlauf, Löschen kopierter Kennwörter und **Bei Schlüsselfehlern
    trotzdem fortfahren** (Vorgabe aus): Unbekannte oder geänderte Host-Schlüssel und Zertifikate – bei Sitzungen,
    Hintergrundabfragen, Proxmox und „Zugangsdaten prüfen“ – werden dann ohne Rückfrage angenommen, nur für
    diese eine Verbindung; gespeichert wird nichts, und jeder Fall erscheint rot in der Fußzeile. Ein geänderter
    Schlüssel kann auf einen fremden Server dazwischen hindeuten – die Zugangsdaten gehen dann trotzdem hinaus.

<p align="center">
  <img src="docs/screenshots/eigenschaften.png" alt="Einstellungen eines Ziels: links die Bereiche, rechts der gewählte Bereich" width="760">
  <br>
  <em>Einstellungen eines Ziels (F4)</em>
  <br><br>
  <img src="docs/screenshots/einstellungen.png" alt="Extras → Einstellungen: Sicherheit" width="760">
  <br>
  <em>Extras → Einstellungen: Sicherheit</em>
  <br><br>
  <img src="docs/screenshots/terminal-einstellungen.png" alt="Einstellungen → Terminal im Farbschema Catppuccin Mocha" width="760">
  <br>
  <em>Einstellungen → Terminal (Catppuccin Mocha, Demo-Daten)</em>
  <br><br>
  <img src="docs/screenshots/darstellung.png" alt="Einstellungen → Darstellung: Farbschema, Baumgröße und Symbolfarben" width="760">
  <br>
  <em>Einstellungen → Darstellung</em>
  <br><br>
  <img src="docs/screenshots/ueber.png" alt="Über remotejoe" width="360">
</p>

Zum Ausprobieren ohne eigene Daten: `remotejoe --demo` (erfundene Ziele, Vorführsitzungen).

**Ablage:** Neue Installationen legen alles in **einem Ordner** unter dem persönlichen Ordner ab:
`~/remotejoe/` (Windows: `%USERPROFILE%\remotejoe\`) mit `config.toml`, `paletten/` (eigene Farbpaletten) und
`daten/` (bekannte Host-Schlüssel, Zertifikate, Browser- und FreeRDP-Profile). Als Vorschlag für die
Schlüsseldatenbank gilt dort `remotejoe.kdbx`. Der Ordner lässt sich mit der Umgebungsvariable `REMOTEJOE_HOME`
wählen. **Bestehende Installationen bleiben, wo sie sind** (`~/.config/remotejoe`, `~/.local/share/remotejoe`);
dasselbe gilt, wenn `XDG_CONFIG_HOME` oder `XDG_DATA_HOME` gesetzt ist. Es wird nichts verschoben. Nicht
mit Syncthing oder Ähnlichem abgleichen, solange der Ordner Browserprofile enthält.

Einstellungen stehen in `~/remotejoe/config.toml` (alte Installationen: `~/.config/remotejoe/config.toml`), z. B.:

```toml
kdbx_path = "/home/benutzer/zugang.kdbx"

[connection]
connect_timeout_secs = 15
keepalive_secs = 30
auto_reconnect = false
connect_all_parallel = 4

[security]
lock_after_idle_mins = 0      # 0 = aus

[update]
check_on_start = false        # beim Start im Hintergrund prüfen

[appearance]
scheme = "system"             # system, hell, dunkel oder datei:<Name>
focus_frame = true
```

## Bauen

Wie man remotejoe unter Ubuntu und Windows selbst baut (Abhängigkeiten, Skripte, MSI, Tests), steht in
[`docs/BAUEN.md`](docs/BAUEN.md).

## Datenschutz und Netzwerkzugriffe

remotejoe verbindet sich nur mit den Zielen, die du einträgst, und – für Updates – mit GitHub. Es gibt keine Telemetrie.
Alle Netzwerkzugriffe im Einzelnen: [`docs/DATENSCHUTZ.md`](docs/DATENSCHUTZ.md).

## Fehler melden und Wünsche

Fehler und Wünsche bitte als [Issue auf GitHub](https://github.com/joeMJ/remotejoe/issues) melden.
Am einfachsten über **Hilfe → Fehler melden / Wunsch …**: Art, Titel und Beschreibung eintragen, auf Wunsch die
letzten Diagnose-Einträge anhängen. Version und System trägt remotejoe selbst ein; IP- und Mailadressen, Rechner-,
Benutzer- und Zielnamen werden vorher ersetzt, die Vorschau zeigt genau, was übergeben wird. „Im Browser öffnen“
öffnet das ausgefüllte Issue auf GitHub, abgeschickt wird es dort von dir (GitHub-Konto nötig). Ist der Text zu lang
für die Adresse, liegt er vollständig in der Zwischenablage. Es kann dauern, bis ein Issue bearbeitet wird.

Hilfreich sind:

- Version (**Hilfe → Über remotejoe**) und System (z. B. Ubuntu 26.04, Windows 11 24H2)
- Art des Ziels (RDP, SSH, VNC, Web, PowerShell, Proxmox, Hyper-V) und was genau passiert
- Schritte, mit denen sich der Fehler wiederholen lässt, und der Wortlaut einer Meldung

**Nie mitschicken:** Kennwörter, Schlüssel, Tokens, die Schlüsseldatenbank (KDBX) oder `config.toml`.
Interne Adressen, Host- und Benutzernamen in Bildschirmfotos und Meldungen bitte unkenntlich machen.

## Lizenz

Apache License 2.0, siehe [`LICENSE`](LICENSE) und [`NOTICE`](NOTICE). Copyright 2026 John Lose (joeMJ).
Verwendete Bibliotheken mit ihren Lizenzen: [`THIRD_PARTY.md`](THIRD_PARTY.md).
