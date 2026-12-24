# Prüft das Programm im aktuellen Ordner mit SonarQube in Docker, lokal und kostenlos. Braucht Docker und Node.
# Der Container lebt nur für diese Prüfung, Passwort und Token gibt es nur im Speicher. Ergebnis: target/sonar.json
# Einstellungen nur für ein Programm, etwa Ausnahmen, stehen dort in sonar-project.properties.
$ErrorActionPreference = 'Stop'
if (!(Test-Path Cargo.toml)) { throw 'Hier liegt keine Cargo.toml.' }
$key = 'programm'
$settings = @("-Dsonar.projectKey=$key", '-Dsonar.sourceEncoding=UTF-8', '-Dsonar.scm.disabled=true', '-Dsonar.qualitygate.wait=true',
    '-Dsonar.working.directory=target/scannerwork', '-Dsonar.rust.clippyReport.reportPaths=target/clippy-report.json')
if (!(Test-Path sonar-project.properties)) {
    $sources = 'src', 'crates', 'plugins', 'tools', 'ablauf', 'packaging', 'installer', '.github', 'build.rs' | Where-Object { Test-Path $_ }
    $settings += "-Dsonar.sources=$($sources -join ',')"
}

docker info *> $null
if ($LASTEXITCODE) { throw 'Docker läuft nicht.' }
# 26.10 ist die letzte Community-Ausgabe, die Rust ohne Zusatzmodul kennt. Den Port wählt Docker, so stören sich zwei Prüfungen nicht
$container = docker run -d --rm -p 127.0.0.1::9000 -e SONAR_TELEMETRY_ENABLE=false sonarqube:26.10.0.133078-community
if ($LASTEXITCODE) { throw 'SonarQube ließ sich nicht starten.' }
try {
    $url = "http://$(docker port $container 9000)"
    # Clippy läuft, während SonarQube startet
    $null = New-Item -ItemType Directory -Force target
    cargo clippy --workspace --locked --all-targets --target-dir target/clippy --message-format=json -- -D warnings > target/clippy-report.json
    # Regeln, die SonarQube nicht kennt, verwirft es ohne Befund: deshalb bricht schon Clippy ab
    if ($LASTEXITCODE) { throw 'Clippy hat etwas gefunden: cargo clippy --workspace --all-targets -- -D warnings' }
    $end = (Get-Date).AddMinutes(5)
    do {
        if ((Get-Date) -gt $end) { throw 'SonarQube startet nicht.' }
        Start-Sleep 2
        $status = try { (Invoke-RestMethod "$url/api/system/status").status } catch { 'startet' }
    } until ($status -eq 'UP')

    function Send-Sonar([string]$Path, [hashtable]$Body, [string]$Password, [string]$Method = 'Post') {
        $basic = [Convert]::ToBase64String([Text.Encoding]::UTF8.GetBytes("admin:$Password"))
        Invoke-RestMethod "$url/api/$Path" -Method $Method -Body $Body -Headers @{ Authorization = "Basic $basic" }
    }
    $pw = 'Pw1!' + [Convert]::ToHexString([Security.Cryptography.RandomNumberGenerator]::GetBytes(12))
    $null = Send-Sonar 'users/change_password' @{ login = 'admin'; previousPassword = 'admin'; password = $pw } 'admin'
    $null = Send-Sonar 'qualityprofiles/set_default' @{ language = 'rust'; qualityProfile = 'Sonar way comprehensive' } $pw
    $env:SONAR_TOKEN = (Send-Sonar 'user_tokens/generate' @{ name = 'scan'; type = 'USER_TOKEN' } $pw).token
    npx -y '@sonar/scan@5.1.0' "-Dsonar.host.url=$url" @settings > target/sonar.log
    $failed = $LASTEXITCODE
    $issues = (Send-Sonar 'issues/search' @{ components = $key; ps = 500 } $pw 'Get').issues
    $spots = (Send-Sonar 'hotspots/search' @{ project = $key; ps = 500 } $pw 'Get').hotspots
    $sums = (Send-Sonar 'measures/component' @{ component = $key; metricKeys = 'ncloc,bugs,vulnerabilities,code_smells,security_hotspots,duplicated_lines_density,cognitive_complexity,alert_status' } $pw 'Get').component.measures
    @{ issues = $issues; hotspots = $spots; measures = $sums } | ConvertTo-Json -Depth 10 | Set-Content target/sonar.json
    $sums | ForEach-Object { "$($_.metric): $($_.value)" }
    $issues | ForEach-Object { "$($_.severity) $($_.rule) $($_.component -replace '^.*:'):$($_.line) $($_.message)" }
    $spots | ForEach-Object { "HOTSPOT $($_.ruleKey) $($_.component -replace '^.*:'):$($_.line) $($_.message)" }
    if ($failed) { throw 'Scan oder Quality Gate ist fehlgeschlagen, siehe target/sonar.log.' }
}
finally {
    $env:SONAR_TOKEN = $null
    docker stop $container > $null
}
