## 0.1.96 – Mehr Schutz beim Sperren, klare Meldung bei abgelehntem Zertifikat und Korrekturen für macOS

**Wichtig für das Update**

- remotejoe benötigt eine Bildschirmauflösung von mindestens 1280 × 720 Pixeln (720p).
- Das Format der Schlüsseldatenbank bleibt gegenüber 0.1.93 bis 0.1.95 gleich. Kommen Sie von 0.1.92 oder älter, beachten Sie die Hinweise zu 0.1.93.

**Änderungen**

- **Sicherheitskorrektur** – Lief beim Sperren noch eine Aufgabe im Hintergrund, blieb ihr Statustext hinter der Entsperrmaske im Programm stehen. Auf dem Bildschirm war er nicht zu sehen, über Bedienungshilfen des Betriebssystems ließ er sich aber auslesen. remotejoe entfernt den Text jetzt beim Sperren und zeigt erst nach dem Entsperren wieder den Status laufender Aufgaben. (#164)
- **Korrektur** – Lehnen Sie unter Windows das Zertifikat einer Webseite ab, steht im Tab jetzt „Zertifikat abgelehnt“ mit dem Namen des Rechners. (#153)
- **Korrektur** – Verhindert eine laufende Aufgabe das Sperren oder Beenden, zeigt der Hinweis unter macOS auch die Überschrift „Sperren oder Beenden derzeit nicht möglich“. Bisher fehlte sie. (#143)
- **Korrektur** – Folgt remotejoe unter macOS der dunklen Systemdarstellung, sind die Symbole im Baum, der Stern der Favoriten und der Sitzungszähler gut zu erkennen. Bisher behielten sie die Farben der hellen Darstellung. (#150)
- **Korrektur** – Unter macOS zeigen die Menüs für „Duplizieren“, „Verschieben nach …“, „Löschen …“ und „Zu Favoriten“ die Tasten, die dort tatsächlich gelten, zum Beispiel ⌘D statt Strg+D. An der Tastenbelegung ändert sich nichts. (#150)
- **Korrektur** – In ausgewählten Zeilen heben sich der Pfeil zum Aufklappen und das Symbol der Favoriten jetzt deutlich vom farbigen Hintergrund ab. (#130, #148)
- **Korrektur** – Die Stecknadel über dem Baum behält beim Wechsel zwischen heller und dunkler Darstellung ihren Farbton. Bisher sah sie nach dem Start anders aus als nach einem Wechsel. (#130)

**Bekannte Einschränkungen**

- Unter Linux kann `install.sh` fälschlich melden, dass die Bibliothek `libQt6PrintSupport.so.6` fehlt. Ist das Paket `libqt6printsupport6` bereits installiert, starten Sie das Skript erneut.
- Bietet ein SSH-Gerät neben dem bekannten Host key einen Host key anderer Art an, meldet remotejoe unter Umständen einen geänderten Host key. Vergleichen Sie den Fingerabdruck auch dann mit dem Gerät, bevor Sie ihn annehmen.

## 0.1.95 – Warnung bei Tastenfolgen, Empfehlung für VNC und Korrekturen an der Oberfläche

**Wichtig für das Update**

- remotejoe benötigt eine Bildschirmauflösung von mindestens 1280 × 720 Pixeln (720p).
- Das Format der Schlüsseldatenbank bleibt gegenüber 0.1.93 und 0.1.94 gleich. Kommen Sie von 0.1.92 oder älter, beachten Sie die Hinweise zu 0.1.93.

**Änderungen**

- **Feature** – Bei RDP-, SSH- und VNC-Zielen warnt remotejoe jetzt direkt unter „Tastenfolge nach dem Verbinden senden“: Ist das Ziel bereits entsperrt, kann die Tastenfolge im falschen Fenster oder Eingabefeld landen und ein Kennwort im Klartext sichtbar machen. Der Hinweis erscheint auch, wenn die Option ausgeschaltet ist. Am Senden der Tastenfolge ändert sich nichts. (#158)
- **Feature** – Bei VNC-Zielen steht unter „Farbtiefe“ eine Empfehlung für Verbindungen zu macOS: „ZRLE“ und „Mittel (16 Bit)“. Ihre Einstellungen bleiben unverändert. (#158)
- **Korrektur** – In einem schmalen Fenster passt sich die Seite „Verbindung“ eines VNC-Ziels an die Breite an. Bisher mussten Sie dort seitlich scrollen. (#158)
- **Korrektur** – Die Übersicht eines Ziels ist nach dem Sperren und Entsperren wieder da, am bisherigen Platz. Bisher fehlte der Tab. (#113)
- **Korrektur** – Bei der Rückfrage zum Host key ist die Überschrift nur noch dann farbig hervorgehoben, wenn sich der Host key geändert hat. Bisher konnte sie nach einem Tabwechsel auch bei einem unbekannten Host key wie eine Warnung aussehen. (#108)
- **Korrektur** – Unter Einstellungen → Sicherheit → „Host keys, Zertifikate“ stehen die Hinweise „Noch nichts angenommen.“ und „Die Schlüsseldatenbank ist gesperrt.“ wieder über dem Suchfeld. (#110)
- **Korrektur** – „Tab als eigenes Fenster“ ist nur noch bei Sitzungen wählbar. Bei anderen Tabs, zum Beispiel Übersicht oder Einstellungen, blieb der Befehl bisher ohne Wirkung. (#132)
- **Korrektur** – Beim Ziehen im Baum erscheint die Ablagelinie nur noch dort, wo Sie den Eintrag ablegen können. Bisher war sie auch am Eintrag „Makros“ zu sehen, obwohl das Ablegen dort nichts bewirkte. (#133)
- **Korrektur** – Das Programm wurde bereinigt, nicht verwendete Bestandteile wurden entfernt. (#89)

**Bekannte Einschränkungen**

- Unter Windows öffnet remotejoe eine ICA-Datei nach dem Download gelegentlich nicht automatisch. Das wurde insbesondere beim direkten Aufruf einer Download-Adresse beobachtet. (#101)
- Lehnen Sie unter Windows das Zertifikat einer Webseite ab, bleibt der Tab leer, und in der Meldung der Statusleiste fehlt der Rechnername. „Neu laden“ fragt wie vorgesehen erneut. (#153)
- Unter Linux kann `install.sh` fälschlich melden, dass die Bibliothek `libQt6PrintSupport.so.6` fehlt. Ist das Paket `libqt6printsupport6` bereits installiert, starten Sie das Skript erneut.
- Bietet ein SSH-Gerät neben dem bekannten Host key einen Host key anderer Art an, meldet remotejoe unter Umständen einen geänderten Host key. Vergleichen Sie den Fingerabdruck auch dann mit dem Gerät, bevor Sie ihn annehmen.

## 0.1.94 – Geschützte Installationen, zuverlässigere Web-Anmeldung und besser sichtbare Häkchen

**Wichtig für das Update**

- Das Format der Schlüsseldatenbank bleibt gegenüber 0.1.93 gleich. Kommen Sie von 0.1.92 oder älter, beachten Sie die Hinweise zu 0.1.93.

**Änderungen**

- **Sicherheitskorrektur** – Unter Linux konnten bei der automatischen Anmeldung an einer Webseite Zeichen des Kennworts sichtbar im Feld für den Benutzernamen landen, wenn die Seite während der Eingabe das Feld wechselte. remotejoe trägt das Kennwort jetzt nur noch in das geprüfte Kennwortfeld ein. Ist das Feld nicht sicher zu erkennen, bricht remotejoe die Anmeldung ab und zeigt einen Hinweis.
- **Sicherheitskorrektur** – Nach dem Sperren und Entsperren konnte ein zusätzlicher Zugangsweg beim Neuverbinden die Zugangsdaten des Hauptwegs verwenden, obwohl für ihn eigene Zugangsdaten oder die Anmeldung von Hand eingestellt waren. Betroffen waren Zugangswege mit demselben Protokoll wie der Hauptweg. Jede Sitzung verwendet jetzt wieder die Anmeldung, mit der sie geöffnet wurde. (#152)
- **Feature** – Solange remotejoe ein eigenes Update installiert, können Sie das Programm nicht sperren oder beenden und keine andere Schlüsseldatenbank öffnen. Ein Hinweis nennt den Grund. Wird in dieser Zeit die Sperre nach Leerlauf fällig, sperrt sich remotejoe direkt nach dem Ende der Installation. Eine reine Suche nach Aktualisierungen verhindert das Sperren nicht. (#114)
- **Korrektur** – Das Programm wurde bereinigt, doppelte Funktionen wurden entfernt. (#154)
- **Korrektur** – Öffnen Sie an einem Ziel mit anderem Protokoll, zum Beispiel SSH, die Web-Oberfläche als Zugangsweg, meldet sich remotejoe auch nach dem Entsperren und „Neu verbinden“ wieder automatisch an. Bisher fehlten die Zugangsdaten. (#152)
- **Korrektur** – Ändern Sie Adresse oder Port eines Web-Zugangswegs, verbindet remotejoe mit der neuen Adresse. Bisher konnte weiterhin die alte Adresse gelten. (#103)
- **Korrektur** – Haben Sie das Zertifikat einer Webseite abgelehnt, fragt remotejoe bei „Neu laden“ erneut. Bisher blieb die Seite leer. (#106)
- **Korrektur** – Ein getrennter Web-Tab zeigt nach dem Entsperren auch in der Mitte „Getrennt“ statt „Verbindet …“. (#136)
- **Korrektur** – Ankreuzfelder zeigen in allen Farbschemata ein deutliches Häkchen statt einer farbigen Fläche, teilweise ausgewählte Einträge einen Strich. Auch leere Felder sind in der dunklen Darstellung gut zu erkennen. (#111, #139)

**Bekannte Einschränkungen**

- Unter Windows öffnet remotejoe eine ICA-Datei nach dem Download gelegentlich nicht automatisch. Das wurde insbesondere beim direkten Aufruf einer Download-Adresse beobachtet. (#101)
- Lehnen Sie unter Windows das Zertifikat einer Webseite ab, bleibt der Tab leer, und in der Meldung der Statusleiste fehlt der Rechnername. „Neu laden“ fragt wie vorgesehen erneut. (#153)
- Unter Linux kann `install.sh` fälschlich melden, dass die Bibliothek `libQt6PrintSupport.so.6` fehlt. Ist das Paket `libqt6printsupport6` bereits installiert, starten Sie das Skript erneut.
- Bietet ein SSH-Gerät neben dem bekannten Schlüssel einen Schlüssel anderer Art an, meldet remotejoe unter Umständen einen geänderten Hostschlüssel. Vergleichen Sie den Fingerabdruck auch dann mit dem Gerät, bevor Sie ihn annehmen.

## 0.1.93 – Schlüsseldatenbank auf mehreren Rechnern, FTPS-Zertifikate und Darstellung

**Wichtig für das Update**

- Die Schlüsseldatenbank erhält ein neues Format. Nach dem ersten Speichern mit 0.1.93 können Sie die Datenbank mit remotejoe 0.1.92 oder älter nicht mehr verwenden. Aktualisieren Sie deshalb zuerst alle Arbeitsplätze.
- Nur wenn in Ihrer `config.toml` die Zeile `index_storage = "index-file"` steht: Sichern Sie vor dem Update die Schlüsseldatenbank und die Datei mit der Endung `.rjindex`. Öffnen Sie die Datenbank danach zuerst an dem Rechner, an dem beide Dateien liegen. Mit dieser Einstellung erkennt remotejoe 0.1.92 das neue Format nicht und kann einen leeren oder veralteten Baum anzeigen. Bearbeiten Sie die Datenbank dann nicht mehr mit 0.1.92.

**Änderungen**

- **Sicherheitskorrektur** – Unter Linux konnten bestimmte D-Bus-Nachrichten den Zugriff auf den Schlüsselbund unterbrechen. remotejoe verwendet jetzt eine andere Anbindung an den Schlüsselbund. Bereits gespeicherte Kennwörter bleiben erhalten.
- **Feature** – remotejoe speichert den Baum mit allen Ordnern und Zielen jetzt immer in der Schlüsseldatenbank. Für einen anderen Rechner genügt damit die `.kdbx`-Datei, bei Bedarf zusammen mit der Schlüsseldatei. Eine vorhandene `.rjindex`-Datei übernimmt remotejoe beim Öffnen einmalig und lässt sie unverändert liegen.
- **Feature** – Hat sich bei FTPS das Zertifikat eines Servers geändert, zeigt remotejoe den bisherigen und den neuen Fingerabdruck. Sie können das neue Zertifikat nach der Prüfung annehmen oder ablehnen. Bisher wurde die Verbindung ohne Rückfrage abgelehnt.
- **Korrektur** – Bei FTPS-Zertifikaten steht als Schlüsseltyp jetzt „X.509“ statt „SHA-256“.
- **Korrektur** – Zugeklappte Ordner bleiben nach „Inventar abfragen“ zugeklappt.
- **Korrektur** – „Felder erkennen“ verwendet bei Web-Zielen keine Feldkennungen mehr, die sich bei jedem Laden der Seite ändern. Bei der automatischen Anmeldung wartet remotejoe, bis die Seite die bisherigen Eingaben verarbeitet hat.
- **Korrektur** – Unter Windows erkennt die Prüfung der angebotenen Dienste geschlossene Ports ohne die bisherige Wartezeit von rund zwei Sekunden je Port.
- **Korrektur** – In der dunklen Darstellung sind Versionsangabe, Symbole, Statusfarben und Ankreuzfelder in Listen besser zu erkennen. Bereits geöffnete Seiten übernehmen einen Wechsel zwischen hell und dunkel vollständig.
- **Korrektur** – Für die integrierte Webansicht unter Linux wurde die zurückgezogene Bibliotheksversion von `field-offset` durch Version 0.3.8 ersetzt.
- **Feature** – Der Eintrag „Makros“ im Baum hat ein eigenes Symbol.

**Bekannte Einschränkungen**

- Unter Linux kann `install.sh` fälschlich melden, dass die Bibliothek `libQt6PrintSupport.so.6` fehlt. Ist das Paket `libqt6printsupport6` bereits installiert, starten Sie das Skript erneut.
- Bietet ein SSH-Gerät neben dem bekannten Schlüssel einen Schlüssel anderer Art an, meldet remotejoe unter Umständen einen geänderten Hostschlüssel. Vergleichen Sie den Fingerabdruck auch dann mit dem Gerät, bevor Sie ihn annehmen.

## 0.1.92 – Sicheres Sperren und gemeinsame Verwaltung von Host keys und Zertifikaten

**Wichtig für das Update**

Die Schlüsseldatenbank erhält ein neues Format. Nach der Umstellung können Sie die Datenbank mit remotejoe 0.1.91 oder älter nicht mehr öffnen. Aktualisieren Sie deshalb zuerst alle Arbeitsplätze.

- **Sicherheitskorrektur** – Wenn Sie remotejoe manuell sperren oder die Leerlaufsperre greift, trennt remotejoe die Sitzungen und schließt offene Dialoge. Die bisherige Wahlmöglichkeit entfällt. Nach dem Entsperren können Sie Sitzungen einzeln neu verbinden.
- **Sicherheitskorrektur** – Unter Windows trennt remotejoe beim Sperren jetzt auch offene Verbindungen zur Prüfung von Zugangsdaten und Zertifikaten.
- **Sicherheitskorrektur** – Auch wenn das Speichern fehlschlägt, sperrt sich remotejoe und zeigt einen Hinweis an. Die ungespeicherte Datenbank und das Hauptkennwort bleiben bis zum Entsperren im Arbeitsspeicher.
- **Korrektur** – Die Liste „Verwaiste KDBX-Einträge“ enthält keine Einträge mehr, die remotejoe selbst benötigt. Dazu gehören das Kennwort für gesicherte Gerätekonfigurationen, die Lizenz und die API-Schlüssel der Ziele. Falls Sie bereits Einträge gelöscht haben, prüfen Sie den Papierkorb der Schlüsseldatenbank, bevor Sie ihn leeren.
- **Neu** – remotejoe speichert akzeptierte Host keys und Zertifikate in der Schlüsseldatenbank. Sie gelten damit an allen Arbeitsplätzen, die dieselbe Datenbank verwenden. Beim ersten Entsperren bietet remotejoe an, die bisherigen Dateien zu übernehmen.
- **Feature** – Unter Einstellungen → Sicherheit → „Host keys, Zertifikate“ können Sie die gespeicherten Einträge einsehen, ändern und löschen.

**Bekannte Einschränkung**

Bereits laufende Aktualisierungsprüfungen und Installationen auf Zielrechnern können während der Sperre ihre Verbindung behalten.

## 0.1.91 – Beenden-Frage als Popup, Anmeldungen mit F2 umbenennen, Korrektur in der Übersicht

- Beenden mit ungespeicherten Änderungen: Die Frage erscheint als Popup im Hauptfenster statt als eigenes Fenster, mit „Speichern und beenden“, „Verwerfen und beenden“ und „Abbrechen“. Enter speichert und beendet, Esc bricht ab. Das gilt auch beim Neustart aus dem Programm heraus und beim Installieren eines Updates. Schlägt das Speichern fehl, bleibt das Programm offen und nennt den Grund.
- F2 an einer Anmeldung im Baum: Der bisherige Name ist eingetragen, Enter übernimmt den neuen. Bisher war das Feld leer, und das Umbenennen endete mit „Objekt nicht gefunden“. Ordner, Benutzername und Kennwort bleiben unverändert.
- Übersicht: Nach dem Umbenennen eines Ziels bleibt das Ergebnis der Dienstprüfung stehen. Bisher konnte dort dauerhaft „Dienste werden geprüft …“ stehen, obwohl nichts geprüft wurde, zum Beispiel bei Zielen ohne Adresse. Ändern sich Adresse, Protokoll oder Port, wird neu geprüft.

## 0.1.90 – Rückfragen und Hinweise als Popup, KDBX 4.0 speichern, Ausgaben verdecken weniger

- Wichtig für alle, die ihre Schlüsseldatenbank auch mit KeePassXC bearbeiten: Bitte aktualisieren. Hat KeePassXC die Datei im Format KDBX 4.0 gespeichert, konnten remotejoe 0.1.89 und älter Änderungen nicht speichern; sie gingen beim Beenden verloren. Ab 0.1.90 speichert remotejoe solche Dateien im Format KDBX 4.1 und zeigt beim ersten Mal einmal den Hinweis „Datenbank wird als KDBX 4.1 gespeichert“. KeePassXC öffnet sie ab Version 2.7.
- Rückfragen, Eingaben und Hinweise erscheinen als Popup in der Mitte des Fensters statt als Leiste über dem Baum. Das Popup hat einen Titel, bei Löschen und Konflikten ein Warnzeichen, die Knöpfe „Abbrechen“ und den Hauptknopf rechts, darunter den Tastenhinweis „Enter = … · Esc = …“. Der Baum bleibt sichtbar. Über dem Baum erscheint nichts mehr.
- Popups lassen sich vollständig mit der Tastatur bedienen: Enter bestätigt, Esc bricht ab. Das gilt auch für Popups, die beim Öffnen eines Tabs erscheinen (z. B. „Warteschlange wiederherstellen“). Tippt man gerade in einer Sitzung, nimmt ein Popup den Fokus nicht weg.
- Umbenennen: Enter bestätigt den neuen Namen (bisher wurde Enter nicht angenommen). Das Namensfeld ist breit genug für lange Namen.
- Auswahl im Popup (z. B. „Verschieben nach“, Zugangsdaten wählen): Liste mit Doppelklick und Enter.
- Popups mit längerem Text werden nicht mehr abgeschnitten; die Höhe richtet sich nach dem umbrochenen Text.
- „Speichern und beenden“: Schlägt das Speichern fehl, erscheint ein Popup mit dem Grund, und das Programm bleibt offen. Bisher stand der Fehler nur in der Statusleiste.
- Korrektur beim Verdecken von Zugangsdaten in gespeicherten Ausgaben („Ausgabe speichern …“, Diagnose): Lange Hex- und Base64-Wörter werden nur noch in Zeilen mit Schlüsselwörtern (Kennwort, Schlüssel, Geheimnis) oder Konto- und Zertifikatswörtern entfernt. Gewöhnliche Zeilen wie Seriennummern, Versionen, Tabellen und MAC-Adressen bleiben lesbar. Stufen hinter einem Kennwortwort (z. B. „password manager“) bleiben stehen; ein Wert dahinter wird weiter entfernt.
- Makro-Editor: Das Hauptfenster wird mit offenem Makro-Editor nicht mehr übermäßig breit. Strg+S speichert auch ein geändertes Makro.
- Neue Einstellungsseite „Allgemein → Sitzungen und Ziele“ (öffnet als erste):
  - „Nach dem Ende einer Sitzung:“ „Tab offen lassen (Wiederverbinden)“ (Vorgabe, wie bisher) oder „Tab schließen“. Geschlossen wird nur, wenn die Sitzung am Ziel beendet wird: SSH, Telnet und PowerShell mit exit oder logout, RDP durch Abmelden oder Trennen in Windows. Bei einem Abbruch (Netz weg, Zeitüberschreitung, Anmeldung gescheitert, Neustart ohne Grund) bleibt der Tab mit „Wiederverbinden“ offen. Serielle Konsole, VNC, Web und Dateitransfer sind nicht betroffen.
  - „Bei neuen Zielen „Übersichtsseite bei Einfachklick nicht öffnen“ vorbelegen“: gilt für Ziele, die ab jetzt angelegt werden; vorhandene Ziele bleiben unverändert.
- Dienstprüfung der Übersicht: Ports ohne Antwort werden einmal nachgeprüft. Geräte, die den ersten Verbindungsversuch verwerfen, erscheinen nicht mehr fälschlich mit allen Diensten geschlossen. Die Prüfung dauert bei solchen Geräten dadurch etwa 4 Sekunden.
- Mausrad: Auswahlfelder und Zahlenfelder ändern sich nur noch, wenn sie angeklickt sind. Sonst rollt das Mausrad die Seite.
- Dateiübertragung: „Abbrechen“ und Esc bei „Warteschlange wiederherstellen“ behalten die gespeicherte Warteschlange; die Frage kommt beim nächsten Öffnen wieder. Nur „Verwerfen“ löscht sie.
- Texte für ein einzelnes Ziel: „Aktualisierungen auf dem Ziel jetzt installieren?“ und „1 Ziel gestartet“.
- Handbuch: Abschnitte zu den Popups, zum Speichern von KDBX 4.0, zum Verdecken in gespeicherten Ausgaben und zu „Sitzungen und Ziele“.

## 0.1.89 – Abbrechen mit Rückmeldung, Korrekturen beim Entsperren; neue Datenbankversion

- Wichtig – neue Datenbankversion: Eine Schlüsseldatenbank, die 0.1.89 einmal gespeichert hat, öffnen ältere Fassungen nicht mehr; sie melden, welche Version nötig ist. Bitte alle Rechner zusammen aktualisieren. Erweiterungen müssen zur Datenbankversion passen und werden zusammen mit remotejoe aktualisiert.
- Entsperren: Nach „Abbrechen“ steht in der Statusleiste „Entsperren abgebrochen“, nach einem fehlgeschlagenen Versuch „Schlüsseldatenbank nicht geöffnet“. Bisher blieb „Schlüsseldatenbank wird entsperrt …“ stehen.
- Statusleiste: Ein abgebrochener Auftrag bleibt als „… – wird abgebrochen …“ sichtbar, bis er wirklich beendet ist.

## 0.1.88 – Warnung bei geändertem Hostschlüssel, Sicherheitskorrektur, Ausgaben ohne Zugangsdaten speichern; neue Datenbankversion

- Wichtig – neue Datenbankversion: Eine Schlüsseldatenbank, die 0.1.88 einmal gespeichert hat, öffnen ältere Fassungen nicht mehr; sie melden, welche Version nötig ist. Bitte alle Rechner zusammen aktualisieren. Erweiterungen müssen zur Datenbankversion passen und werden zusammen mit remotejoe aktualisiert.
- Sicherheitskorrektur: Abfragen im Hintergrund, bei denen Telnet erlaubt ist, konnten nach einem abgelehnten, geänderten Hostschlüssel auf Telnet wechseln und das Kennwort dabei unverschlüsselt senden. Die Abfrage endet jetzt mit der Warnung; ein Wechsel auf Telnet findet nicht mehr statt.
- Sicherheitskorrektur: Am Ziel oder an einem Unterordner eingetragene Zugangsdaten gehen jetzt dem benannten Datensatz eines Ordners darüber vor. Bisher wurden in diesem Fall die Zugangsdaten des Ordners gesendet. Wichtig: Betroffene Ziele melden sich nach dem Update mit ihren eigenen Zugangsdaten an.
- Geänderter Hostschlüssel: Abfragen im Hintergrund brechen weiterhin vor der Anmeldung ab und senden kein Kennwort. Neu ist eine Warnkarte in der Übersicht mit dem bisher bekannten und dem jetzigen Fingerabdruck und den Knöpfen „Neuen Schlüssel übernehmen und abfragen“, „Nur dieses Mal abfragen“ und „Abbrechen“.
- Terminal: „Ausgabe speichern …“ im Menü der Sitzung speichert die Ausgabe ohne Zugangsdaten.
- Terminal: „Alles auswählen“ nimmt den ganzen Inhalt samt Rücklauf, nicht nur den sichtbaren Ausschnitt.
- Serielle Konsole: Die Sitzung wird nicht mehr von selbst in den Datenordner mitgeschrieben. Die Ausgabe lässt sich über „Ausgabe speichern …“ ablegen.
- Zugangsdaten in Geräteausgaben und Fehlermeldungen werden verdeckt („[entfernt]“).
- Speichern: Änderungen aus Erweiterungen werden kurz danach von selbst gespeichert. Vor dem Sperren (Strg+L und Leerlauf) wird Ungespeichertes immer gespeichert; schlägt das Speichern fehl, wird nicht gesperrt und eine Meldung erscheint.
- Abbrechen: Laufende Abfragen von Erweiterungen an Geräten (z. B. Makroläufe) lassen sich über den Auftrag in der Statusleiste abbrechen; die Verbindung wird sofort getrennt. Was das Gerät bis dahin geantwortet hat, bleibt erhalten (Zugangsdaten verdeckt).
- Geräte, die einen einzelnen Befehl über SSH ablehnen und danach die Verbindung trennen: Für die nächste Sitzung wird neu verbunden.
- Zugangsdaten gelten erst als geteilt, wenn mehrere Ziele oder Ordner denselben Eintrag nutzen.
- Beim Umbenennen eines Ziels oder Ordners wird sein eigener Zugangsdaten-Eintrag mit umbenannt, solange er noch den alten Namen trägt.
- Eine offene Übersicht zeigt nach dem Bearbeiten (z. B. Umbenennen) sofort den neuen Stand.
- Tastenfolge nach dem Verbinden: Die Erklärung ist ein aufklappbarer Block mit den Abschnitten Schritte, Variablen, Tasten und Grenzen; die Variable des zweiten Zugangsdatensatzes ist richtig benannt. Bei RDP bietet „Beispiel einfügen“ mehrere Beispiele an.
- Einstellungsdatei: Einträge, die diese Programmversion nicht kennt, bleiben beim Speichern erhalten. Ohne Änderung wird die Datei nicht geschrieben.
- Befehlszeilen-Sitzungen erkennen die Eingabeaufforderung auch in Untermodi mit Leerzeichen.
- Statusleiste: Erweiterungen können den Fortschritt eines laufenden Auftrags anzeigen.
- Baum und Übersicht: Erweiterungen können Ordnern ein Symbol, eine Farbe und einen Zusatztext geben und Karten direkt unter dem Kopf der Übersicht beitragen.
- Die Texte der Oberfläche stehen durchgehend in der Sie-Form.
- Handbuch: Abschnitte zum geänderten Hostschlüssel, zum Speichern von Ausgaben, zur seriellen Konsole ohne Mitschrift, zur Tastenfolge, zur Einstellungsdatei und zum Sperren und Speichern.

## 0.1.87 – VNC: Bildeinstellungen, Text tippen, Makros; neue Datenbankversion

- Wichtig – neue Datenbankversion: Eine Schlüsseldatenbank, die 0.1.87 einmal gespeichert hat, öffnen ältere Fassungen nicht mehr; sie melden, welche Version nötig ist. Bitte alle Rechner zusammen aktualisieren. Erweiterungen müssen zur Datenbankversion passen: Ältere Erweiterungen laufen weiter, ändern aber nichts mehr und melden das.
- VNC – Bildeinstellungen je Ziel: Bildkodierung (Tight, ZRLE, Hextile, Raw), Farbtiefe (24, 16 oder 8 Bit), Bildqualität und Komprimierung. Tight mit JPEG ist neu und braucht deutlich weniger Daten.
- VNC – die Fußzeile zeigt nach dem Verbinden Kodierung, Farbtiefe, Bildgröße und die Datenmenge des ersten Bildes.
- VNC – „Text tippen …“ und „Zwischenablage tippen“ (auch Strg+Umschalt+V) senden Text Zeichen für Zeichen als Tastendrücke, auch an Gegenstellen, die keine Zwischenablage annehmen (z. B. die Bildschirmfreigabe von macOS). „Abbrechen“ hält das Tippen an.
- VNC – Makros laufen auch in VNC-Sitzungen, mit den Schritten „Senden“ und „Pause“. Makros mit „Warten auf“ werden dort mit einer klaren Meldung abgelehnt.
- Makros: neuer Schritt „Pause“; „Passt für Sitzungen“ kennt VNC.
- VNC – Tastenfolge nach dem Verbinden jetzt auch für VNC-Ziele.
- Tastenfolge: neuer Schritt „Klick x y“ (Bildpunkte) bzw. „Klick 50% 91%“ (Prozent des Bildes) für RDP und VNC, z. B. um am Sperrbildschirm von macOS ins Kennwortfeld zu klicken; dazu ein Hinweis in den VNC-Einstellungen.
- Automatische Symbole: Dateien mit Endungen wie „-solid-full“ oder „-regular“ im Namen werden zugeordnet, ein genau passender Name geht vor. Unter Darstellung → Symbole steht, welche vorgeschlagenen Dateien im Ordner fehlen.
- macOS: Im Abbild (.dmg) liegt „Installieren.txt“ (deutsch und englisch) mit den Schritten für Installation und ersten Start.
- Handbuch: Kapitel zur Installation unter macOS; Abschnitte zu den VNC-Einstellungen, VNC-Sitzungen, Makro-Pause und Symbolnamen.

## 0.1.86 – Makros mit Schlagwörtern, einheitliche Kopfkarten, automatische Symbole

- Makros mit Schlagwörtern: Makros bekommen Schlagwörter (mit Vorschlägen beim Tippen) und die Angabe „Passt für“, getrennt nach Sitzungsart (SSH, Telnet, seriell) und Geräteart (Server, Switch, Netzwerkgerät).
- Makros über Ordner: Ordner geben Makros über Schlagwörter an die enthaltenen Ziele weiter („Makros für enthaltene Ziele“); am Ziel lässt sich das abschalten.
- „Makro ausführen“ hat ein Suchfeld und eine Gliederung: Für dieses Ziel, Vom Ordner, Alle Makros.
- Einheitliche Kopfkarten in den Übersichten: Pfad darüber, Name links, Adresse rechts oben, Zugang und Port in der Unterzeile, kleine Knöpfe mit Symbol.
- Automatische Symbole: Erweiterungen können Zielen ein Symbol aus dem Ordner der eigenen Symbole zuordnen, wenn dort eine passend benannte Datei liegt. Ein selbst gewähltes Symbol geht immer vor. Die Symbole erscheinen im Baum und in den Reitern von Sitzungen und Übersichten. remotejoe liefert keine Symboldateien mit.
- Spalten mit Adressen, Namen, Versionen und Status werden nicht mehr abgeschnitten (Mindestbreite).
- In schmalen Fenstern brechen Knopf- und Kachelzeilen um, statt die Seite zu verbreitern.
- Handbuch: neue Abschnitte zu Makros, Kopfkarten und automatischen Symbolen.

## 0.1.85 – Eigene Symbole für Ziele und Ordner

- Eigene Symbole: In den Eigenschaften lässt sich unter „Symbol“ für jedes Ziel und jeden Ordner ein eigenes Symbol wählen – 224 eingebaute Symbole aus Font Awesome Free (CC BY 4.0), mit Suche.
- Eigene Dateien: SVG- oder PNG-Dateien im Ordner `daten/symbole` des Datenordners erscheinen unter „Eigene Symbole“; „Ordner öffnen“ legt ihn bei Bedarf an. Sie werden nie mit remotejoe weitergegeben; fehlt eine Datei auf einem anderen Rechner, gilt das normale Symbol.
- Acht Farben, passend zum hellen und dunklen Design; die Vorschau zeigt das Symbol auf hellem und dunklem Grund.
- Ordner können Symbol und Farbe an ihren Inhalt weitergeben (Haken „weitergeben“).
- Vorgaben für neue Objekte (Farbe, Ordnersymbol) unter Extras → Einstellungen … → Darstellung.
- Der Reiter einer Verbindung zeigt das eigene Symbol des Ziels in seiner Farbe.
- Die Ladezeit beim Start bleibt unverändert; Symbole werden erst bei Bedarf gezeichnet.
- Gäste von Hypervisoren lassen sich beim Aufklappen live abfragen (Einstellung unter Darstellung, je Ziel überschreibbar); die Konsole eines Gastes geht auch über einen weiteren Zugangsweg des Hypervisors.
- Die Inventarabfrage über einen SSH-Zugangsweg nutzt dessen eigene Zugangsdaten (Vorrang wie beim Verbinden).
- Die Eingabeaufforderung wird zuverlässiger erkannt.
- Laufende Aufträge in der Statusleiste zählen „seit … s“ im Sekundentakt hoch.
- Speichern: Kann eine Änderung nicht in die Datenbank übernommen werden, meldet remotejoe einen Fehler, statt sie still zu verwerfen.
- Handbuch: neuer Abschnitt „Eigene Symbole“.

## 0.1.84 – Suche in den Auswahlfeldern verständlicher

- Auswahl von Anmeldeobjekten: Ein Klick ins Feld zeigt die Liste aller Einträge; Tippen filtert sie nach Teilen des Namens. Im leeren Feld steht „Tippen zum Suchen“.

## 0.1.83 – Suche in der Anmeldeauswahl, Zertifikate für Erweiterungen

- Anmeldeobjekte: Die Auswahl in den Eigenschaften eines Ziels und bei den Zugangswegen lässt sich durchsuchen – Tippen filtert die Liste nach Teilen des Namens.
- Schlüssel und Zertifikate prüfen: neuer Schalter „Zugriffe der Erweiterungen mitprüfen“. Er übernimmt die HTTPS-Zertifikate auch für Erweiterungen, die sie getrennt vom Browser speichern; nach einem Umzug der Schlüsseldatenbank fragen sie dann nicht mehr einzeln nach.

## 0.1.82 – Zugangsdaten kopieren, sichtbare Statusmeldungen, erste Fassung für macOS

- Anmeldeobjekte: Rechtsklick → „Benutzernamen kopieren“ und „Kennwort kopieren“, wie bei Zielen. Die beiden Einträge sind rot hinterlegt; das Kennwort gilt in der Zwischenablage als geheim und wird nach der eingestellten Frist wieder gelöscht.
- Statusleiste: Kurzmeldungen wie „Zu Favoriten“, „Gespeichert“ oder „Speichern fehlgeschlagen“ erscheinen jetzt im Hinweisfeld unten; bisher waren sie nicht zu sehen. Fehlermeldungen stehen rot.
- Dunkles Farbschema: In „Zugangsdaten prüfen“ und „Inventar für alle abfragen“ war die Schrift einer Spalte schwarz auf dunkel; jetzt in der Farbe des Schemas.
- Speichern: Scheitert das Schreiben von Einstellungen, Schlüsseldatenbank oder Sicherung, bleibt keine Zwischendatei (`.…tmpNNNN`) mehr neben der Datei liegen; die vorhandene Datei bleibt unverändert.
- Diagnoseprotokoll entfernt
- macOS: erste Fassung für Macs mit Apple-Chip (macOS 27.2 oder neuer) als `remotejoe-0.1.82-macos-aarch64.dmg`. Nur ad hoc signiert, nicht von Apple beglaubigt; der erste Start braucht einen Handgriff, siehe [Installation (macOS)](docs/INSTALLATION.md#installation-macos). Updates werden auf dem Mac nur angezeigt, nicht eingespielt.

## 0.1.81 – Dateitransfer (SFTP, FTP, FTPS)

- Neuer Zieltyp „Dateitransfer“ für SFTP, FTP und FTPS (explizit über TLS). Die Karte zeigt links die lokalen und rechts die entfernten Verzeichnisse mit Baum und Dateiliste (Größe, Typ, Änderungszeit, Berechtigungen, Besitzer), darunter das Protokoll aller Befehle und die Warteschlange.
- Übertragen per Doppelklick, Kontextmenü, Knopf „Übertragen“ oder Ziehen und Ablegen, auch aus dem Dateimanager; ganze Ordner samt Unterordnern. Die Warteschlange zeigt Fortschritt, Geschwindigkeit und Restzeit, kennt Prioritäten, Abbrechen und erneutes Versuchen und führt fehlgeschlagene und erfolgreiche Übertragungen getrennt. Sie arbeitet über mehrere Verbindungen gleichzeitig (einstellbar).
- Gibt es die Zieldatei schon: Überschreiben, Überschreiben wenn neuer, wenn die Größe abweicht, Fortsetzen, Umbenennen oder Überspringen, auf Wunsch für die ganze Warteschlange. Abgebrochene Übertragungen lassen sich fortsetzen. Heruntergeladene Dateien erhalten die Änderungszeit vom Server.
- Auf dem Server: Verzeichnis erstellen (und betreten), neue Datei, Umbenennen, Löschen, Dateiberechtigungen (auch rekursiv), URLs kopieren, Ansehen/Bearbeiten mit dem Standardprogramm und Rückladen nach dem Speichern.
- Verzeichnisvergleich (Unterschiede farbig) und synchronisiertes Durchsuchen beider Seiten; Tastatur mit Enter, Rücktaste, F5, Entf und F2. Die Karte merkt sich je Ziel Verzeichnisse, Spalten, Teiler und eine offene Warteschlange.
- Eigenschaften mit den Reitern Allgemein, Erweitert, Übertragungs-Einstellungen und Zeichensatz: Protokoll, Verschlüsselung, anonyme Anmeldung, Standardverzeichnisse, Übertragungsmodus Standard/Aktiv/Passiv, Begrenzung der Verbindungen, Zeichensatz der Dateinamen.
- „Dateitransfer“ auch als weiterer Zugangsweg, z. B. an einem SSH-Ziel mit denselben Zugangsdaten. SFTP geht auch durch einen SSH-Tunnel. Unbekannte Server-Schlüssel und Zertifikate fragt die Sicherheitsabfrage ab, geänderte blockieren die Verbindung.
- „Zugangsdaten prüfen“ und der Import aus anderen Verbindungsmanagern kennen den neuen Zieltyp.
- Handbuch: neues Kapitel „Die Dateitransfer-Karte“.
- Datenbestände mit einem Dateitransfer-Ziel verlangen 0.1.81 oder neuer. Erweiterungen bitte gemeinsam aktualisieren.

## 0.1.80 – Dateiübertragung für Erweiterungen, WireGuard-Tunnel entfernt

- Erweiterungen können über ein Anmeldeobjekt Verzeichnisse eines Servers lesen sowie Dateien holen und ablegen, per SFTP (auch ohne Shell, nur SFTP-Subsystem), FTP und FTPS. FTPS-Zertifikate werden wie bei HTTPS über den angenommenen Fingerabdruck geprüft. Grundlage für Repositorys, aus denen Geräte Dateien selbst abholen; keine Änderung an Oberfläche oder Verhalten des Programms.
- Erweiterungen können in Befehlszeilen-Sitzungen Rückfragen eines Geräts beantworten, auch mit dem Kennwort eines anderen Anmeldeobjekts (z. B. wenn ein Gerät selbst eine Datei von einem Server holt); das Kennwort erscheint nirgends im Protokoll.
- Sicherheit: Abhängigkeiten cookie 0.18.3, url 2.5.9 und curve25519-dalek 5.1.0 (behebt drei gemeldete Schwachstellen).
- WireGuard-Tunnel entfernt: Mit ihr entfällt die Bibliothek boringtun samt der darin gemeldeten Schwachstelle RUSTSEC-2026-0620.

## 0.1.79 – Handbuch im Programm, Vorlagen löschen, Programmbereinigung

- Menü Hilfe → „Handbuch …“ (F1) öffnet das Anwenderhandbuch als PDF mit dem PDF-Programm des Systems. Das Handbuch liegt dem Programm bei (Linux: share/doc/remotejoe.pdf, Windows: remotejoe.pdf im Programmordner) und beschreibt alle Funktionen mit Menüwegen, Einstellungen und Bildern.
- Vorlagen lassen sich löschen: Rechtsklick → Hinzufügen → Aus Vorlage → „Vorlage löschen“, je Vorlage mit Rückfrage. Ziele, die aus der Vorlage entstanden sind, bleiben unverändert.
- Programmbereinigung: Einige Felder und Menüpunkte ohne Funktion sind entfernt.

## 0.1.78 – Schutz vor unvollständigen Änderungen durch Erweiterungen, Pflege

- Schutz: Eine Erweiterung kann das Verzeichnis nicht mehr durch ein unvollständiges ersetzen. Abgelehnt wird eine Änderung, die sich auf ein anderes Verzeichnis bezieht oder bei der mehr als 10 Ziele und zugleich mehr als ein Fünftel aller Ziele verschwänden; dann wird nichts geändert, und die Meldung empfiehlt, die Erweiterungen zu aktualisieren. Übliche Änderungen (Ordner anlegen, Ziele verschieben, einzelne Ziele löschen) bleiben möglich.
- Erweiterungen, die für 0.1.78 gebaut sind, lesen ein Verzeichnis mit Zielarten, die sie nicht kennen, trotzdem ein: Sie lassen diese Ziele aus und ändern dann nichts am Verzeichnis. Ein neuer Zieltyp legt Erweiterungen damit nicht mehr lahm.
- „Über remotejoe“: Die Erweiterungen stehen als Liste untereinander; die Verbindungsarten nennen auch Telnet, die serielle Konsole und „weitere“; alle Knöpfe stehen in einer Reihe.
- Menü Hilfe: neuer Punkt „Nach Erweiterungsupdates suchen …“ unter „Nach Updates suchen“. Er öffnet die Seite der Erweiterungen und startet die Prüfung (sichtbar mit eingespielter Lizenz).

## 0.1.77 – Serielle Konsole, Übersichtsseite abschaltbar

- Neuer Zieltyp „Konsole (seriell)“ für Konsolenkabel an Switches, Access Points, Firewalls und kleinen Rechnern: Schnittstelle (COM3, /dev/ttyUSB0) mit Liste der gefundenen Schnittstellen und „Neu suchen“, Baudrate, Datenbits, Parität, Stoppbits, Flusskontrolle und Zeilenende frei wählbar (Vorgabe 115200 8N1). Das Terminal ist dasselbe wie bei SSH und Telnet, mit Kopieren, Einfügen, Suchen, Tastenfolgen und Makros.
- Eine Schnittstelle kann nur eine Sitzung gleichzeitig halten; ein zweiter Versuch nennt die offene Sitzung. Ist die Schnittstelle von einem anderen Programm belegt, fehlt sie oder fehlen die Rechte, sagt die Meldung das (unter Linux mit dem Hinweis auf die Gruppe dialout).
- Mitschrieb: Auf Wunsch (Vorgabe an) landet alles Empfangene je Sitzung in einer Datei unter Datenordner/protokolle/konsole/; der Pfad steht in der Fußzeile des Tabs.
- Erweiterungen können Vorlagen je Gerätefamilie anbieten (Feld „Vorlage“ im Zielobjekt); ohne Erweiterung gibt es das Feld nicht.
- Zielobjekt: Haken „Übersichtsseite bei Einfachklick nicht öffnen“. Ein Klick im Baum wählt das Ziel dann nur aus; Doppelklick verbindet wie gewohnt. Die Übersicht bleibt über die Ordnerübersicht erreichbar.
- Einstellungen → Lizenz und Erweiterungen: „Jetzt suchen“ prüft die Update-Quelle auf neuere Erweiterungen, ohne etwas herunterzuladen (Ergebnis je Erweiterung in der Liste); „Neu starten“ beendet remotejoe und startet es neu.
- Datenbestände mit einem Konsolen-Ziel verlangen 0.1.77 oder neuer (ältere Fassungen kennen den Zieltyp nicht).

## 0.1.76 – Schneller Zielbaum, Ordner sortieren

- Deutlich schnellerer Aufbau des Zielbaums bei großen Datenbeständen: bisher viele Sekunden, jetzt Millisekunden.
- Zielbaum, Rechtsklick auf einen Ordner → „Inhalt alphabetisch sortieren“: sortiert nur diese Ebene nach Namen (Zahlen natürlich, „Haus 2“ vor „Haus 10“; Umlaute wie ihr Grundbuchstabe) und speichert die Reihenfolge. Strg+Z macht es rückgängig.
- Einstellungen → Darstellung: „Beim alphabetischen Sortieren Ordner vor Zielen“ (Vorgabe an) und „Beim alphabetischen Sortieren gruppierte Ordner zuerst“ (Vorgabe aus). Beide wirken nur beim Sortieren.
- VNC: Anmeldung mit Benutzer und Kennwort (Sicherheitstyp 30, z. B. Bildschirmfreigabe von macOS). Ein VNC-Ziel mit Benutzername nutzt sie von selbst, wenn die Gegenstelle sie anbietet.
- Diagnoseprotokoll: jeder Aufbau des Zielbaums steht mit Knotenzahl und Dauer im Protokoll.

## 0.1.75 – Telnet

- Neuer Zieltyp „Telnet“ (Port 23) für ältere Geräte ohne SSH: Terminal wie bei SSH, mit Kopieren, Einfügen und Tastenfolgen. Die Anmeldung mit den hinterlegten Zugangsdaten läuft von selbst (Benutzer und Kennwort je einmal); ohne Zugangsdaten meldet man sich von Hand an.
- Telnet ist unverschlüsselt: Benutzer, Kennwort und alle Eingaben gehen im Klartext über das Netz. Die Sitzung zeigt das dauerhaft rot in der Fußzeile. Telnet nur in vertrauenswürdigen Netzen und nur für Geräte ohne SSH verwenden.
- Wer ein Telnet-Ziel speichert, trägt „braucht remotejoe 0.1.75“ in die Schlüsseldatenbank ein; ältere Fassungen öffnen sie danach nicht mehr.
- Makros laufen jetzt auch in Telnet-Sitzungen.
- Import und Export kennen den Typ Telnet.
- Erweiterungen können im Zielbaum ein Ziel unter einem anderen Ziel desselben Ordners anzeigen lassen (nur Darstellung, zugeklappt mit Anzahl; der Datenbestand bleibt unverändert).

## 0.1.74 – Schneller mit Erweiterungen, Diagnoseprotokoll

- Spürbar schneller mit Erweiterungen: Das Programm reicht den Datenbestand jetzt nur noch nach einer Änderung neu an die Erweiterungen weiter.
- Einstellungen → Diagnose: neuer Schalter „Diagnoseprotokoll schreiben“. Er zeichnet für die Fehlersuche auf, was in der Oberfläche geschieht, und welche Aufrufe von Erweiterungen länger als 50 ms dauern. Das Protokoll bleibt auf dem Rechner; „Ordner öffnen“ zeigt es an.
- Erweiterungen können festlegen, ab welcher Programmversion ihre Daten gelesen werden. Eine ältere Fassung meldet dann klar, welche Version nötig ist.
- Datenschutzhinweise: neuer Absatz zum Diagnoseprotokoll.

## 0.1.73 – Fenstergröße unter Windows

- Windows: Nach dem Öffnen einer Web-Seite ließ sich das Fenster nicht mehr über die Ränder in der Größe ändern. Das geht jetzt wieder an allen Kanten und Ecken, auch mit offener Web-Seite. Reicht eine Web-Seite bis an den Fensterrand, bleibt neben ihr ein schmaler Streifen zum Ziehen frei.

## 0.1.72 – Kontextmenü aufgeräumt

- Zielbaum, Kontextmenü: neues Untermenü „Umwandeln“; Umwandeln und „Aufgaben“ stehen jetzt in einem eigenen Abschnitt zwischen Trennlinien.
- „Benutzernamen kopieren“ und „Kennwort kopieren“ sind rot hinterlegt, damit sie im Menü auffallen.
- Hilfe → Neuigkeiten: die Menüpunkte ohne Auslassungspunkte.
- Übersicht: Ziele mit erkannter Geräteart (Switch, Controller, AP, Router) zeigen immer die Geräte-Anordnung – Laufzeit, IP-Adresse, Seriennummer und Version als Kacheln, die MAC in der Kopfzeile.
- Zielbaum: Router haben ein eigenes Symbol.
- SNMP: Geräte, die eine sehr große Nachrichtengröße angeben, lassen sich lesen (angepasste Kopie der Bibliothek snmp2).
- Datenschutzhinweise: neuer Absatz zu Ansprechpartnern an Ordnern; sie sind freiwillig und bleiben in der verschlüsselten Schlüsseldatenbank.

## 0.1.71 – Neuigkeiten schließen

- Hilfe → Neuigkeiten: Der Tab „Neuigkeiten Erweiterungen“ lässt sich wieder über das Kreuz schließen (in 0.1.69 und 0.1.70 blieb er offen).

## 0.1.70 – Einfügen unter Ubuntu 24.04

- Linux (Ubuntu 24.04): remotejoe stürzte beim Einfügen aus der Zwischenablage in ein mehrzeiliges Feld ab (z. B. beim Einfügen der Lizenz, per Rechtsklick → Einfügen oder Strg+V). Ursache war die Qt-Fassung von Ubuntu 24.04 unter Wayland. remotejoe fügt in diese Felder jetzt selbst als reinen Text ein; der Absturz tritt nicht mehr auf.

## 0.1.69 – Suche im Zielbaum

- Suche im Zielbaum: Eine Suche klappt nur noch die Ordner auf dem Weg zu Treffern auf; ein gefundener Ordner bleibt zu (sein Inhalt ist mit dem Pfeil erreichbar). Nach der Suche kommt der Aufklappzustand von vorher zurück. Behebt das bekannte Problem aus 0.1.68.
- Suche einstellbar (Einstellungen → Darstellung → Suche im Zielbaum): Suchen ab 4 Zeichen, Suche beim Tippen oder erst mit Enter, beim Tippen 3 Sekunden Pause (alles änderbar). Enter sucht immer sofort, auch mit weniger Zeichen. Unter dem Suchfeld steht, wie viele Zeichen noch fehlen.
- Enter im Suchfeld wirkt wieder (sucht und springt in den Baum); bisher kam die Taste dort nicht an.
- Schlüsseldatenbank: Enthält sie etwas, das erst eine neuere Fassung lesen kann, steht die nötige Fassung in der Datei; ältere Fassungen ab 0.1.68 melden das klar, statt mit einem Ladefehler abzubrechen.

## 0.1.68 – Windows-Update, Tabs und Zielbaum

**Windows-Update:** Läuft gerade eine andere Installation (z. B. Windows Update), wartet remotejoe jetzt, statt mit einer Fehlermeldung des Windows Installers abzubrechen, und installiert danach von selbst (Issue #1).

- Windows-Update: „Windows installiert gerade etwas anderes – warte, das Update startet danach von selbst …“ mit „Nicht warten“, höchstens 10 Minuten. Fehler des Windows Installers werden verständlich gemeldet, mit Hinweis, was zu tun ist. Jede Installation schreibt ein Protokoll in den Datenordner (`update\`, die letzten 5); die Meldung nennt die Datei.
- Zielbaum: Neuer Knopf „Alle zuklappen“ in der Kopfzeile „Ziele“ (neben der Stecknadel). Er klappt den ganzen Baum auf einmal zu; der Baum bleibt auch nach einer Suche zu.
- Tabs: Das Rechtsklick-Menü eines Tabs hat „Tab schließen“ und „Alle Tabs schließen“ (mit Rückfrage).
- Übersicht: Erweiterungen können festlegen, welche vier Kacheln die Übersicht eines Ziels zeigt.
- Schlüsseldatenbank: Braucht eine Datenbank eine neuere Fassung von remotejoe, meldet remotejoe ab dieser Fassung klar „Diese Schlüsseldatenbank braucht remotejoe … oder neuer“ und lässt die Daten unverändert, statt mit einem unverständlichen Ladefehler abzubrechen.

**Bekannte Probleme:**

- Suche im Zielbaum: Eine Suche klappt alle Ordner auf, auch die gesamten Inhalte gefundener Ordner. Nach der Suche bleibt der Baum teilweise ganz aufgeklappt. Abhilfe bis zur Behebung: „Alle zuklappen“.
- Windows: Der Zielbaum kann nach dem Start ganz aufgeklappt sein, auch wenn ein Startzustand gespeichert ist. Die Ursache wird untersucht. Abhilfe: „Alle zuklappen“.

## 0.1.67 – Speicherplatz der Web-Ziele, robuste Erweiterungen

**Speicherplatz:** In 0.1.66 hat das Aufräumen des Web-Zwischenspeichers die eigentlichen Platzfresser nicht erfasst. Das ist jetzt behoben. Nach dem ersten Entsperren räumt remotejoe den Altbestand im Hintergrund weg.

- Linux: Die Web-Engine leerte den Speicher mancher Seiten nie; eine Controller-Oberfläche brachte es auf über 1 GB pro Stunde. Web-Ziele halten die Daten der Seite jetzt nur noch während der Sitzung, Anmeldungen bleiben erhalten. Was sich eine Seite selbst merkt (z. B. Ansichtseinstellungen), gilt nur bis zum Schließen des Tabs.
- Windows: Jedes Web-Ziel hatte einen eigenen Browser-Ordner mit rund 70 MB nachgeladener Zusatzteile. Alle Web-Ziele teilen sich jetzt einen Ordner, mit eigenem Profil je Ziel; die Zusatzteile werden nicht mehr geladen. Gespeicherte Anmeldungen auf Webseiten gehen dabei einmalig verloren, remotejoe meldet automatisch neu an.
- Erweiterungen laden: über eine einzige Verbindung statt vieler einzelner. Das hilft bei Anschlüssen, die viele Verbindungen kurz hintereinander verwerfen. Zusammengehörige Erweiterungen werden nur gemeinsam aktualisiert. Netzfehler werden als Netzfehler gemeldet, mit Schritt und Server, statt „nicht in der Update-Quelle“.
- Erweiterungen aus Datei (neu, Einstellungen → Updates → Erweiterungen): „Aus Datei einspielen …“ mit Prüfung vor dem Einspielen; nur mit laufender Wartung.
- Kein Absturz mehr durch unpassende Erweiterungen: Unverträgliche Fassungen werden nicht geladen. Endete ein Start unerwartet, startet remotejoe einmal ohne Erweiterungen und zeigt eine Leiste. Notausgang: Startparameter `--ohne-erweiterungen`.

## 0.1.66 – Web-Zwischenspeicher und Suche

*Veröffentlicht am 23.11.2026*

**Platz zurück:** Web-Ziele haben ihren Zwischenspeicher bisher unbegrenzt aufbewahrt; der Datenordner konnte dadurch mehrere GB groß werden. Nach dem ersten Entsperren mit 0.1.66 räumt remotejoe einmal im Hintergrund auf. Anmeldungen und angenommene Zertifikate bleiben erhalten.

- Web-Zwischenspeicher (neu, Einstellungen → Daten): Grenze je Ziel (Vorgabe 50 MB) und Aufbewahrung (Vorgabe 7 Tage), beides einstellbar. Liegt der Zwischenspeicher eines Ziels über der Grenze oder wurde das Ziel so lange nicht geöffnet, wird er geleert; Profile gelöschter Ziele werden nach dieser Zeit entfernt. Die Seite zeigt den belegten Platz; „Zwischenspeicher jetzt aufräumen“ leert sofort alle Zwischenspeicher und meldet, wie viel frei geworden ist. „Felder erkennen“ hinterlässt kein eigenes Profil mehr.
- Suche im Zielbaum: Nach dem Leeren der Suche kommt der vorherige Aufklappzustand zurück, auch wenn sich der Baum während der Suche neu aufgebaut hat. Bisher blieb der Baum nach einer Suche mit vielen Treffern ganz aufgeklappt.

## 0.1.65 – Tab-Wechsel, Cipher-Suites und Web-Anmeldung

*Veröffentlicht am 23.11.2026*

**Wichtig für ältere Geräte:** Ältere, unsichere SSH-Verfahren bietet remotejoe nur noch an, wenn sie unter Einstellungen → Sicherheit → Cipher-Suites zugelassen sind (Vorgabe: aus). Geräte, die nur solche Verfahren können, melden nach dem Update „Schlüsselaustausch gescheitert“ mit Verweis auf diese Einstellung. Vorher bitte prüfen, ob für das Gerät neuere Firmware verfügbar ist.

- Cipher-Suites (neu, Einstellungen → Sicherheit): zwei Stufen. „Ältere SSH-Verfahren“ (SHA-1-Schlüsselaustausch, AES-CBC, HMAC-SHA1, DSA-Schlüssel) und zusätzlich „sehr alte Verfahren“ (3DES, Diffie-Hellman-Gruppe 1). Sie werden nur angeboten, wenn ein Gerät die aktuellen nicht kann. Die Option „Ältere Verfahren“ an einem Ziel bzw. Tunnel wirkt nur mit dieser Freigabe.
- Tabs wechseln: Strg+Umschalt+Bild↑/↓ wechselt zum Tab links bzw. rechts (mit Umlauf). Einstellungen → Tastatur: Tastenfolgen frei belegbar, wahlweise nur außerhalb von Sitzungen. Strg+Bild↑/↓ wechselt weiterhin immer. Extras → „Tastenkürzel …“ öffnet die Seite.
- Web-Anmeldung: Die Feldkennungen der Anmeldeseite (Verbindung) heißen jetzt „Feldkennung Benutzername / Kennwort / Anmeldeknopf (CSS-Selektor)“ und stehen unter „Erweitert: Felder der Anmeldeseite“ (aufgeklappt, sobald etwas eingetragen ist). Wird eine eingetragene Kennung auf der Seite nicht gefunden, nimmt remotejoe die automatische Erkennung und meldet das einmal, statt die Anmeldung abzubrechen.
- Fehler melden: Die Knöpfe heißen „Fehler an GitHub melden“ und „Abbrechen“; der Browser öffnet sich wieder. Ist der Text zu lang für die Adresse oder öffnet sich kein Browser, liegt der vollständige Text in der Zwischenablage.
- Erweiterungen: „ד schließt auch Tabs der Erweiterungen. Erweiterungen können HTTPS-Schnittstellen eines Ziels nutzen, ohne Zugangsdaten zu sehen (über ein Ticket des Programms, Zertifikat per Fingerabdruck bestätigt). Ein Ziel kann dafür ein benanntes Geheimnis tragen (z. B. einen API-Schlüssel), das nie angezeigt wird.
- Parallele Abfragen über Tickets: Ein gerade benutztes Ticket bleibt gültig; gleichzeitige Abfragen brechen nicht mehr ab. Meldungen sagen „Ticket“ statt „Zugangsschein“.

## 0.1.64 – Neuigkeiten und Tabs

*Veröffentlicht am 22.11.2026*

Fehlerbehebung zu 0.1.63.

- Neuigkeiten: Der Tab lässt sich wieder schließen; der Hinweis unter dem Kopf entfällt.
- Tabs: Kurze Titel werden nicht mehr in der Mitte gekürzt. Bei voller Leiste werden lange Titel höchstens auf 160 Pixel schmaler, danach blättert die Leiste mit den Pfeilen.

## 0.1.63 – Neues Aussehen

*Veröffentlicht am 22.11.2026*

Überarbeitete Oberfläche bei gleicher Ladezeit.

- Fenster und Tabs: Tabs ganz oben, der aktive Tab als helle Karte, die übrigen flach mit Trennstrichen; keine Leiste mehr über den Tabs. Runde Fensterecken (Einstellungen → Darstellung, abschaltbar): unter Windows 11 rundet das System, unter Windows 10 und in Remotedesktop-Sitzungen rundet remotejoe selbst; unter Linux sitzt das Fenster bündig am Bildschirmrand. Alle Farben folgen weiter dem gewählten Farbschema.
- Sprechende Symbole in Baum, Menüs, Kontextmenüs und Einstellungen (Font Awesome Free).
- Zielbereich: Kopfzeile „Ziele“ mit Stecknadel. Gelöst klappt der Bereich ein und öffnet sich beim Überfahren der Registerkarte „Ziele“ am linken Rand; nach dem Verbinden klappt er wieder zu. F9 klappt ihn auf und zu, Strg+F öffnet die Suche. Verzögerungen sind einstellbar.
- Favoriten stehen als Ordner oben im Zielbaum (abschaltbar); die Auswahlliste der Ansichten entfällt. Die Suche steht unten im Zielbereich.
- Einstellungen eines Ziels als übersichtlicher Baum: das Ziel, darunter der Hauptweg mit Verbindung, Zugangsdaten, Tunnel und Aufgaben sowie jeder weitere Zugangsweg einzeln; Zugangswege direkt dort hinzufügen und entfernen.
- Extras → Einstellungen als Baum mit Gruppen (Sicherheit, Darstellung, Daten, Lizenz und Erweiterungen, Claude, Updates).
- Neu: Einstellungen → Updates. Programm-Updates mit Suche beim Programmstart und in regelmäßigen Abständen (alle N Stunden, Tage oder Wochen), Proxy und Protokoll; der bisherige Tab „Programm-Update“ entfällt, Hilfe → „Nach Updates suchen“ öffnet die Seite. Mit Lizenz zusätzlich „Erweiterungen“: Bezug, eigenes Kennwort (im Schlüsselbund) oder das der Lizenz, Aktualisieren und Protokoll.
- Neuigkeiten: Beim ersten Start einer neuen Version zeigt remotejoe die Änderungen; später unter Hilfe → Neuigkeiten.
- Erste Schritte: Nach dem Anlegen der Schlüsseldatenbank zeigen Hinweise, wo Menü und erstes Ziel zu finden sind; jederzeit unter Hilfe → Erste Schritte.
- Hinzufügen nur noch über das Kontextmenü des Zielbaums (Rechtsklick → Hinzufügen, Strg+N).
- Lizenzen und Bibliotheken Dritter als übersichtliche Seite mit Inhaltsverzeichnis; Links öffnen im Browser.
- Das Logo bei leerem Tabbereich führt zur Projektseite.

## 0.1.62 – Programm-Updates für alle über GitHub

*Veröffentlicht am 22.11.2026*

Fehlerbehebung zu 0.1.61.

- Programm-Update: „Nach Updates suchen“ findet neue Versionen für alle über GitHub, auch mit Lizenz. Bisher meldete remotejoe mit Lizenz eine ältere Version als aktuell.
- Einstellungen → Lizenz: Die Lizenz betrifft nur noch die Erweiterungen; Beschriftungen entsprechend angepasst.
- Kleinere Textanpassungen bei Zwischenablage-Dateien (Empfangsordner) und Anmeldeobjekten.

## 0.1.61 – Absturz beim Einfügen der Lizenz behoben

*Veröffentlicht am 22.11.2026*

Fehlerbehebung zu 0.1.60.

- Einstellungen → Lizenz: Beim Einfügen einer Lizenz über das Kontextmenü konnte remotejoe abstürzen, wenn sich die Seite gleichzeitig nach einem Download neu aufbaute (unter anderem Ubuntu 24.04 mit Wayland). Das Eingabefeld bleibt jetzt bestehen, und die Seite baut sich erst nach dem Schließen offener Menüs neu auf.

## 0.1.60 – eine Fassung mit ladbaren Erweiterungen

*Veröffentlicht am 22.11.2026*

Neu: RDP-Ordnerfreigaben und Dateien über die Zwischenablage je Ziel; eine Fassung für alle mit signiert geladenen Erweiterungen.

- RDP: Ordnerfreigaben je Ziel (Eigenschaften → Freigaben). Freigegebene Ordner erscheinen in der Sitzung als Laufwerke; fehlende Ordner werden beim Verbinden gemeldet.
- RDP: Dateien über die Zwischenablage je Ziel schaltbar (Richtung, Grenze je Vorgang 16, 64 oder 256 MiB, Empfangsordner für Dateien). Größere Vorgänge werden abgelehnt und gemeldet.
- Einstellungen → Lizenz: Stand je Erweiterung, „Erweiterungen aktualisieren“ und „Lizenz entfernen“. Der Fenstertitel zeigt „remotejoe basic“ bzw. „remotejoe advanced“, sobald eine Erweiterung aktiv ist.
- Über-Dialog: Lizenz und Bibliotheken Dritter im eingebauten Leser mit Suche statt über den Desktop.
- Programm-Update: Bei „aktuell“ zeigt der Reiter die gefundene Version statt „–“.
- Windows: --demo, --screenshots und --fenster-zuruecksetzen wirken auch über die Befehlszeile; das Paket enthält Qt PrintSupport.
- Linux: install.sh prüft zusätzlich libqt6printsupport6 (Ubuntu: sudo apt install libqt6printsupport6).
- Code überarbeitet: Aufbau des Programms vereinfacht, Schnittstellen und Tests vereinheitlicht.
