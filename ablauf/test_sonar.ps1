# pwsh ablauf/test_sonar.ps1, ohne Docker: nur das Lesen von sonar.ps1 und das Blättern durch die Befunde
$ErrorActionPreference = 'Stop'
$problems = $null
$ast = [Management.Automation.Language.Parser]::ParseFile("$PSScriptRoot/sonar.ps1", [ref]$null, [ref]$problems)
if ($problems) { throw $problems[0] }
function Send-Sonar($Path, $Body) {
    $from = ($Body.p - 1) * $Body.ps
    @{ paging = @{ total = $count }; issues = @(1..10000 | Where-Object { $_ -gt $from -and $_ -le $from + $Body.ps -and $_ -le $count }) }
}
Invoke-Expression $ast.Find({ $args[0].Name -eq 'Get-All' -and $args[0].Body }, $true).Extent.Text
foreach ($count in 0, 1, 500, 501, 1001) {
    $got = @(Get-All 'issues/search' @{ components = 'x' } 'issues')
    if ($got.Count -ne $count -or ($count -and $got[-1] -ne $count)) { throw "$count Befunde, gelesen: $($got.Count)" }
}
'ok'
