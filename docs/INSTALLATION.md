# remotejoe installieren

Für remotejoe ist eine Bildschirmauflösung von mindestens 1280 × 720 Pixeln (720p) erforderlich. Bei einer VM gilt diese Mindestauflösung für den Desktop, auf dem remotejoe läuft.

- [Linux (Ubuntu)](#installation-linux-ubuntu)
- [Windows](#installation-windows) – mit [Zertifikat des Herausgebers](#zertifikat-des-herausgebers)
- [macOS](#installation-macos) – Apple-Chip, nicht von Apple beglaubigt

## Installation (Linux, Ubuntu)

**Voraussetzungen:** Ubuntu 26.04 oder 24.04 (24.04: eigenes Paket), `curl`, `tar`, `zstd` und `openssl`. Kein `sudo` für das Programm selbst nötig – es wird im eigenen Benutzerkonto installiert (`~/.local`). Die benötigten Systembibliotheken (Qt 6, FreeRDP 3, WebKitGTK) kommen aus den Ubuntu-Paketquellen; das Skript prüft sie und nennt fehlende Pakete.

```bash
curl -fsSL https://raw.githubusercontent.com/joeMJ/remotejoe/main/install.sh | bash
```

Das Skript lädt die neueste signierte Veröffentlichung per HTTPS von GitHub, prüft Signatur und Prüfsumme, installiert nach `~/.local/opt/remotejoe`, legt den Starter und das Programmsymbol im Anwendungsmenü an und räumt danach auf.

**Erst ansehen, dann ausführen:**

```bash
curl -fsSLO https://raw.githubusercontent.com/joeMJ/remotejoe/main/install.sh
less install.sh
bash install.sh
```

**Aktualisieren:** im Programm **Hilfe → Nach Updates suchen …** (Pakete sind mit Ed25519 signiert und werden vor der Installation geprüft, siehe [`UPDATE.md`](UPDATE.md)) oder den Installationsbefehl erneut ausführen. Einstellungen und Schlüsseldatenbank bleiben unberührt.

**Deinstallieren:**

```bash
curl -fsSL https://raw.githubusercontent.com/joeMJ/remotejoe/main/install.sh | bash -s -- --uninstall
```

Entfernt Programm, Starter und Symbole. Dein Ordner `~/remotejoe` (Einstellungen, Daten) und deine Schlüsseldatenbank bleiben erhalten.

---

## Installation (Windows)

> [!IMPORTANT]
> **Vor der ersten Installation: das Zertifikat des Herausgebers eintragen.**
> Die MSI ist mit einem selbst ausgestellten Zertifikat signiert. Ohne eingetragenes Zertifikat meldet Windows
> einen „unbekannten Herausgeber“. Einmalig in einer PowerShell **als Administrator** den Befehl aus
> [Zertifikat des Herausgebers](#zertifikat-des-herausgebers) einfügen – er prüft Prüfsumme und Fingerabdruck,
> bevor er etwas einträgt. Das Eintragen ist freiwillig; ohne es bestätigt man die Warnung bei der Installation von Hand.

**Voraussetzungen:** Windows 10 oder 11 (64 Bit). Keine Administratorrechte nötig.

- **WebView2-Laufzeit** von Microsoft für Web-Ziele (Seiten im Tab). Unter Windows 10/11 meist schon
  vorhanden; fehlt sie, weist remotejoe beim Start mit einem Link darauf hin. Alle anderen Verbindungen
  gehen auch ohne.
- **PowerShell 7** (`pwsh`) für PowerShell-Remoting und Hyper-V-Ziele, z. B. `winget install Microsoft.PowerShell`.

**Installieren:** die Datei `remotejoe-<Version>-windows-x86_64.msi` von der
[Release-Seite](https://github.com/joeMJ/remotejoe/releases/latest) laden und doppelklicken. Sie installiert
nur für das eigene Benutzerkonto nach `%LOCALAPPDATA%\Programs\remotejoe`, legt eine Verknüpfung im
Startmenü an und erscheint unter „Apps und Features“. Die Visual-C++-Laufzeit ist enthalten.
Die MSI und die Programme sind signiert; damit Windows den Herausgeber kennt, siehe
[Zertifikat des Herausgebers](#zertifikat-des-herausgebers).

> [!NOTE]
> **Warnung „Der Computer wurde durch Windows geschützt“:** Microsoft Defender SmartScreen zeigt diese
> Meldung bei Dateien, die noch selten heruntergeladen wurden – auch wenn sie signiert sind. So geht es weiter:
>
> 1. Auf **Weitere Informationen** klicken.
> 2. Prüfen, dass bei **Herausgeber** steht: `documentjoe, documentjoe Code Signing (privat)`.
> 3. Nur dann **Trotzdem ausführen** wählen.
>
> Steht dort „Unbekannter Herausgeber“, ist entweder das [Zertifikat](#zertifikat-des-herausgebers)
> nicht eingetragen oder die Datei wurde verändert. Dann vor dem Ausführen die Prüfsumme vergleichen
> (PowerShell im Download-Ordner, Wert muss mit der Datei `….msi.sha256` der Release-Seite übereinstimmen):
>
> ```powershell
> Get-FileHash .\remotejoe-<Version>-windows-x86_64.msi -Algorithm SHA256
> ```

**Aktualisieren:** **Hilfe → Nach Updates suchen …** zeigt eine neue Version an und öffnet die
Release-Seite. Die neue MSI einfach darüber installieren; sie ersetzt die alte Fassung.

**Deinstallieren:** unter „Apps und Features“ (bzw. „Installierte Apps“) bei **remotejoe**. Dein Ordner
`%USERPROFILE%\remotejoe` (Einstellungen, Daten) und deine Schlüsseldatenbank bleiben erhalten.

### Zertifikat des Herausgebers

Die Windows-Pakete sind mit einem **selbst ausgestellten** Zertifikat signiert. Damit Windows bei der
Installation keinen „unbekannten Herausgeber“ meldet, kann man den öffentlichen Teil dieses Zertifikats
einmalig als vertrauenswürdig eintragen.

- Datei: [`docs/zertifikat/documentjoe-codesigning.cer`](zertifikat/documentjoe-codesigning.cer)
- Name: `CN=documentjoe Code Signing (privat), O=documentjoe`, gültig bis 07.10.2041
- Verwendung: **nur Code-Signatur** (Schlüsselverwendung „Digitale Signatur“, erweiterte Verwendung „Codesignatur“).
  Es ist keine Zertifizierungsstelle und kann keine anderen Zertifikate ausstellen; für Webseiten (TLS) oder
  E-Mail taugt es nicht.
- Fingerabdruck (SHA-1): `C595450070432A501AADD72366C837AFB268740A`

**Eintragen** – PowerShell **als Administrator** öffnen, den ganzen Block kopieren und einfügen
(Windows 10 und 11, auch im eingeschränkten Sprachmodus). Das Skript lädt die Datei, prüft Prüfsumme
(SHA-256) und Fingerabdruck und trägt das Zertifikat nur dann ein, wenn beides stimmt. Ist es schon
eingetragen, tut es nichts.

```powershell
& {
    $ErrorActionPreference = 'Stop'
    $ProgressPreference    = 'SilentlyContinue'
    $url    = 'https://raw.githubusercontent.com/joeMJ/remotejoe/main/docs/zertifikat/documentjoe-codesigning.cer'
    $thumb  = 'C595450070432A501AADD72366C837AFB268740A'
    $sha256 = '6F672EFA23A39A4C26693BA4F979A4368E657400BCB9EA8E05214E29C80E5DAE'
    $stores = [ordered]@{ 'Root' = 'Vertrauenswürdige Stammzertifizierungsstellen'; 'TrustedPublisher' = 'Vertrauenswürdige Herausgeber' }
    $file   = Join-Path $env:TEMP 'documentjoe-codesigning.cer'
    function Step($t) { Write-Host "  ..   $t" -ForegroundColor Gray }
    function Ok($t)   { Write-Host "  OK   $t" -ForegroundColor Green }
    function Fail($t) { Write-Host "  FEHLER  $t" -ForegroundColor Red }

    Write-Host ''
    Write-Host '  remotejoe - Zertifikat des Herausgebers eintragen' -ForegroundColor Cyan
    Write-Host '  =================================================' -ForegroundColor Cyan
    Write-Host ''

    if (-not (whoami /groups | Select-String -SimpleMatch 'S-1-16-12288' -Quiet)) {
        Fail 'Diese PowerShell läuft nicht als Administrator.'
        Write-Host '         Bitte PowerShell mit "Als Administrator ausführen" öffnen und erneut einfügen.' -ForegroundColor Yellow
        Write-Host ''
        return
    }

    $missing = @($stores.Keys | Where-Object { -not (Test-Path "Cert:\LocalMachine\$_\$thumb") })
    if ($missing.Count -eq 0) {
        Ok 'Das Zertifikat ist bereits eingetragen. Es ist nichts zu tun.'
        Write-Host ''
        return
    }

    try {
        Step 'Zertifikat von GitHub laden'
        try {
            Invoke-WebRequest -Uri $url -OutFile $file -UseBasicParsing
        } catch {
            & curl.exe -fsSL -o $file $url
            if ($LASTEXITCODE -ne 0) { throw 'Das Zertifikat konnte nicht geladen werden. Bitte die Internetverbindung prüfen.' }
        }
        Ok 'Geladen'

        Step 'Echtheit prüfen'
        if ((Get-FileHash -Algorithm SHA256 -LiteralPath $file).Hash -ne $sha256) {
            throw 'Die Prüfsumme stimmt nicht. Das Zertifikat wird NICHT eingetragen.'
        }
        $cert = Get-PfxCertificate -FilePath $file
        if (-not $cert -or $cert.Thumbprint -ne $thumb) {
            throw 'Der Fingerabdruck stimmt nicht. Das Zertifikat wird NICHT eingetragen.'
        }
        Ok "Echt: $($cert.Subject)"
        Write-Host "         Fingerabdruck $thumb, gültig bis $($cert.NotAfter.ToString('dd.MM.yyyy'))" -ForegroundColor Gray

        foreach ($s in $missing) {
            Step "Eintragen in: $($stores[$s])"
            Import-Certificate -FilePath $file -CertStoreLocation "Cert:\LocalMachine\$s" | Out-Null
            Ok 'Eingetragen'
        }
        Write-Host ''
        Write-Host '  Fertig. Installationspakete von remotejoe werden jetzt als vertrauenswürdig erkannt.' -ForegroundColor Green
    } catch {
        Fail $_.Exception.Message
    } finally {
        if (Test-Path -LiteralPath $file) { Remove-Item -LiteralPath $file -Force }
    }
    Write-Host ''
}
```

Das Eintragen ist **freiwillig**. Weil das Zertifikat selbst ausgestellt ist, braucht Windows es an zwei Stellen:
unter „Vertrauenswürdige Stammzertifizierungsstellen“, damit die Signatur überhaupt als gültig gilt, und unter
„Vertrauenswürdige Herausgeber“, damit Windows den Herausgeber kennt. Danach vertraut Windows allem, was mit diesem
Schlüssel signiert ist – nur als Programmsignatur, nicht für Webseiten oder E-Mail. Das verbleibende Risiko: Wer den
privaten Schlüssel hätte, könnte Programme signieren, denen dieser Rechner dann vertraut. Wer das nicht möchte, lässt
es weg und bestätigt die Warnung bei der Installation von Hand. Die Warnung von SmartScreen zu selten
heruntergeladenen Dateien kann trotzdem erscheinen; sie hängt nicht am Zertifikat.

**Wieder entfernen** – ebenfalls in einer PowerShell als Administrator einfügen:

```powershell
& {
    $thumb  = 'C595450070432A501AADD72366C837AFB268740A'
    $stores = [ordered]@{ 'Root' = 'Vertrauenswürdige Stammzertifizierungsstellen'; 'TrustedPublisher' = 'Vertrauenswürdige Herausgeber' }

    Write-Host ''
    Write-Host '  remotejoe - Zertifikat des Herausgebers entfernen' -ForegroundColor Cyan
    Write-Host '  =================================================' -ForegroundColor Cyan
    Write-Host ''

    if (-not (whoami /groups | Select-String -SimpleMatch 'S-1-16-12288' -Quiet)) {
        Write-Host '  FEHLER  Diese PowerShell läuft nicht als Administrator.' -ForegroundColor Red
        Write-Host '         Bitte PowerShell mit "Als Administrator ausführen" öffnen und erneut einfügen.' -ForegroundColor Yellow
        Write-Host ''
        return
    }

    foreach ($s in $stores.Keys) {
        $path = "Cert:\LocalMachine\$s\$thumb"
        if (Test-Path $path) {
            try {
                Remove-Item $path -ErrorAction Stop
                Write-Host "  OK   Entfernt aus: $($stores[$s])" -ForegroundColor Green
            } catch {
                Write-Host "  FEHLER  $($stores[$s]): $($_.Exception.Message)" -ForegroundColor Red
            }
        } else {
            Write-Host "  --   Nicht vorhanden in: $($stores[$s])" -ForegroundColor Gray
        }
    }
    Write-Host ''
}
```

## Installation (macOS)

**Voraussetzungen:** Mac mit Apple-Chip (M1 oder neuer) und macOS 27.2 oder neuer. Keine Administratorrechte nötig.
Für PowerShell- und Hyper-V-Ziele zusätzlich PowerShell 7 (siehe unten).

> [!IMPORTANT]
> **Die Mac-Fassung ist nicht von Apple beglaubigt.** Sie ist nur ad hoc signiert, ohne Zertifikat eines
> Apple-Entwicklerkontos. macOS blockiert deshalb den ersten Start einer aus dem Internet geladenen Fassung („Apple
> konnte nicht überprüfen, ob ‚remotejoe‘ frei von Schadsoftware ist“). Du entscheidest selbst, ob du dem Programm
> vertraust. Prüfe dazu die Prüfsumme, die Quelle und den Quelltext.

### 1. Herunterladen und prüfen

Aus der Veröffentlichung auf GitHub `remotejoe-<Version>-macos-aarch64.dmg` und die zugehörige `.sha256` laden, dann im
Terminal im Download-Ordner:

```bash
shasum -a 256 -c remotejoe-*-macos-aarch64.dmg.sha256
```

Erwartet wird `OK`.

### 2. Installieren

1. Die `.dmg` öffnen und `remotejoe.app` in den Ordner **Programme** ziehen.
2. Die `.dmg` auswerfen.

### 3. Ersten Start freigeben

Weil die App aus dem Internet stammt, trägt sie die Markierung „Quarantäne“. Zwei Wege führen zum Start:

**Weg A – mit dem Terminal (empfohlen, ein Befehl):**

```bash
xattr -dr com.apple.quarantine /Applications/remotejoe.app
```

Der Befehl entfernt nur die Quarantäne-Markierung dieser App. Danach startet remotejoe normal per Doppelklick.

**Weg B – über die Systemeinstellungen:**

1. `remotejoe.app` einmal per Doppelklick öffnen; macOS meldet, dass die App nicht geöffnet wurde. **Fertig** wählen.
2. **Systemeinstellungen → Datenschutz & Sicherheit**, unten bei „remotejoe wurde blockiert“ **Dennoch öffnen** wählen
   und mit dem Kennwort bzw. Touch ID bestätigen.

### 4. Beim ersten Start

- **Lokales Netzwerk:** macOS fragt, ob remotejoe Geräte im lokalen Netzwerk finden und sich mit ihnen verbinden darf.
  **Erlauben** wählen, sonst erreicht remotejoe keine Ziele im eigenen Netz.
- **Schlüsselbund:** Merkst du dir das Hauptkennwort im Schlüsselbund (optional, Vorgabe aus), fragt macOS einmal nach
  dem Zugriff.
- Danach wie unter Linux und Windows: Schlüsseldatenbank anlegen oder öffnen, siehe Handbuch.

### PowerShell 7 (optional)

Für PowerShell-Sitzungen und Hyper-V-Ziele braucht remotejoe ein lokal installiertes PowerShell 7, z. B. über
[Homebrew](https://brew.sh):

```bash
brew install powershell
```

Unter macOS geht PowerShell-Remoting nur über **SSH** (wie unter Linux), siehe [`POWERSHELL-REMOTING.md`](POWERSHELL-REMOTING.md).

### Aktualisieren

Unter macOS spielt remotejoe keine Updates selbst ein. Ein Austausch bräche die Signatur der App. **Hilfe → Nach
Updates suchen …** zeigt eine neue Fassung an und öffnet die Veröffentlichung. Zum Aktualisieren die neue `.dmg` laden
und die Schritte 1 bis 3 wiederholen; die alte `remotejoe.app` dabei ersetzen. Einstellungen und Schlüsseldatenbank
bleiben erhalten.

### Deinstallieren

`remotejoe.app` aus **Programme** in den Papierkorb legen. Dein Ordner `~/remotejoe` (Einstellungen, Daten) und deine
Schlüsseldatenbank bleiben erhalten; lösche sie bei Bedarf von Hand.
