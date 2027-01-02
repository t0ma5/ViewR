# Installs the finished program, updates it, and removes it again. Only for the machines of GitHub: it takes away a ViewR
# that is installed.
param([Parameter(Mandatory)] [string] $Exe)
$ErrorActionPreference = 'Stop'
if (-not $env:GITHUB_ACTIONS) { throw 'This would remove the ViewR of this PC.' }

$place = "$env:LOCALAPPDATA/Programs/ViewR/ViewR.exe"
$apps = 'HKCU:/Software/Microsoft/Windows/CurrentVersion/Uninstall/ViewR'
$link = "$env:APPDATA/Microsoft/Windows/Start Menu/Programs/ViewR.lnk"

function Assert-That([bool] $Good, [string] $What) {
    if (-not $Good) { throw "Not true: $What" }
    "ok: $What"
}
function Invoke-ViewR([string] $File, [string[]] $Words) {
    $p = Start-Process $File -ArgumentList $Words -PassThru
    if (-not $p.WaitForExit(60000)) { $p.Kill(); throw "'$Words' did not end" }
    Assert-That ($p.ExitCode -eq 0) "'$Words' ended with $($p.ExitCode)"
}
function Get-Value([string] $Key, [string] $Name) {
    $k = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey($Key.Replace('/', [string][char]92))
    if ($k) { $k.GetValue($Name) }
}

foreach ($round in 'new', 'update') {
    Invoke-ViewR $Exe '--install'
    Assert-That ((Get-FileHash $Exe).Hash -eq (Get-FileHash $place).Hash) "$round`: the program is in its place"
    Assert-That (Test-Path $link) "$round`: it is in the start menu"
    Assert-That ((Get-ItemProperty $apps).DisplayVersion -eq (Get-Item $place).VersionInfo.ProductVersion) "$round`: the version is in the list of apps"
}
Assert-That ((Get-Value 'Software/RegisteredApplications' 'ViewR') -like '*Capabilities') 'Windows knows it for the default apps'
foreach ($ending in 'jpg', 'heic', 'nef') {
    $kind = Get-Value 'Software/ViewR/Capabilities/FileAssociations' ".$ending"
    Assert-That ((Get-Value "Software/Classes/$kind/shell/open/command" '') -like '*ViewR.exe" "%1"') "$ending has a command"
    Assert-That ($null -ne (Get-Value "Software/Classes/.$ending/OpenWithProgids" $kind)) "$ending offers it"
}

# while it runs, an update must work, too
$app = Start-Process $place -PassThru
Start-Sleep -Seconds 2
Assert-That (-not $app.HasExited) 'the installed one runs'
Invoke-ViewR $Exe '--install'
Stop-Process $app
Start-Sleep -Seconds 1

Invoke-ViewR $place '--uninstall', '--quiet'
for ($i = 0; $i -lt 50 -and (Test-Path (Split-Path $place)); $i++) { Start-Sleep -Milliseconds 200 }
Assert-That (-not (Test-Path (Split-Path $place))) "its folder is gone $(Get-ChildItem (Split-Path $place) -ErrorAction Ignore)"
$helper = Join-Path ([IO.Path]::GetTempPath()) 'ViewR-remove.exe'
for ($i = 0; $i -lt 50 -and (Test-Path $helper); $i++) { Start-Sleep -Milliseconds 200 }
Assert-That (-not (Test-Path $helper)) 'its helper is gone'
Assert-That (-not (Test-Path $apps)) 'it is not in the list of apps'
Assert-That (-not (Test-Path $link)) 'it is not in the start menu'
Assert-That ($null -eq (Get-Value 'Software/RegisteredApplications' 'ViewR')) 'it is not in the default apps'
Assert-That ($null -eq (Get-Value 'Software/Classes/.jpg/OpenWithProgids' 'ViewR.jpg')) 'jpg does not offer it'
