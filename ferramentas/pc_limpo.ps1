# Prova do instalador num Windows limpo (Windows Sandbox). Nada é instalado neste PC.
# Uso: powershell -ExecutionPolicy Bypass -File ferramentas\pc_limpo.ps1
# Abre uma janela do Sandbox, espera o relatório e a fecha.
param(
    [string]$Setup = '',
    [int]$PrazoSegundos = 420
)

$ErrorActionPreference = 'Stop'
$Raiz = Split-Path -Parent $PSScriptRoot
if (-not $Setup) { $Setup = Join-Path $Raiz 'saida\Noclip-Setup.exe' }
$Sandbox = Join-Path $env:SystemRoot 'System32\WindowsSandbox.exe'
foreach ($arquivo in $Setup, $Sandbox) {
    if (-not (Test-Path -LiteralPath $arquivo)) {
        [Console]::Error.WriteLine("ERRO: não encontrado: $arquivo")
        exit 1
    }
}
if (Get-Process -Name 'WindowsSandbox*' -ErrorAction SilentlyContinue) {
    [Console]::Error.WriteLine('ERRO: o Windows Sandbox já está aberto. Feche e tente de novo.')
    exit 1
}

$Pasta = Join-Path ([IO.Path]::GetTempPath()) ("noclip-pc-limpo-" + [Guid]::NewGuid().ToString('N'))
[void](New-Item -ItemType Directory -Path $Pasta)
Copy-Item -LiteralPath $Setup -Destination (Join-Path $Pasta 'Noclip-Setup.exe')

# Roda lá dentro.
$dentro = @'
$ErrorActionPreference = 'Stop'
$prova = 'C:\prova'
$linhas = New-Object System.Collections.ArrayList
function Anotar([string]$nome, [bool]$ok, [string]$extra = '') {
    [void]$linhas.Add(('{0} {1} {2}' -f $(if ($ok) { 'OK  ' } else { 'ERRO' }), $nome, $extra).TrimEnd())
}
function Rodar([string]$exe, [string[]]$argumentos, [int]$prazo = 60) {
    $p = Start-Process -FilePath $exe -ArgumentList $argumentos -PassThru
    $null = $p.Handle
    if (-not $p.WaitForExit($prazo * 1000)) { $p.Kill(); return -1 }
    return $p.ExitCode
}
try {
    [void]$linhas.Add('Windows ' + [Environment]::OSVersion.Version)
    $app = Join-Path $env:LOCALAPPDATA 'Programs\Noclip'
    $exe = Join-Path $app 'Noclip.exe'
    $dados = Join-Path $env:LOCALAPPDATA 'Noclip'
    $run = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'

    $c = Rodar "$prova\Noclip-Setup.exe" @('/VERYSILENT', '/SUPPRESSMSGBOXES', '/TASKS=autostart,desktopicon')
    Anotar 'instala sem administrador' (($c -eq 0) -and (Test-Path $exe)) "código $c"
    Start-Sleep 5
    $p = @(Get-Process Noclip -ErrorAction SilentlyContinue)
    Anotar 'abre sozinho depois de instalar' ($p.Count -eq 1) "$($p.Count) processo(s)"
    if ($p.Count) { Anotar 'memória' ($p[0].PrivateMemorySize64 -lt 120MB) ('{0:N0} MB' -f ($p[0].PrivateMemorySize64 / 1MB)) }
    Anotar 'atalhos' ((Test-Path "$env:APPDATA\Microsoft\Windows\Start Menu\Programs\Noclip.lnk") -and (Test-Path "$([Environment]::GetFolderPath('Desktop'))\Noclip.lnk"))
    Anotar 'inicia com o Windows' ((Get-ItemProperty $run).Noclip -eq "`"$exe`"")
    Anotar 'não cai sem nenhuma IA instalada' (@(Get-Process Noclip -ErrorAction SilentlyContinue).Count -eq 1)

    # Instalar por cima com o Noclip aberto precisa esperar: fecha antes, como a pessoa faria.
    Get-Process Noclip -ErrorAction SilentlyContinue | Stop-Process -Force
    Start-Sleep 1
    Anotar 'confere' ((Rodar $exe @('--conferir')) -eq 0)
    $c = Rodar "$prova\Noclip-Setup.exe" @('/VERYSILENT', '/SUPPRESSMSGBOXES')
    Anotar 'instala por cima' ($c -eq 0) "código $c"
    Start-Sleep 3
    Get-Process Noclip -ErrorAction SilentlyContinue | Stop-Process -Force
    Start-Sleep 1

    [void](New-Item -ItemType Directory -Force $dados)
    Set-Content (Join-Path $dados 'marca.txt') 'fica'
    $c = Rodar (Join-Path $app 'unins000.exe') @('/VERYSILENT', '/SUPPRESSMSGBOXES')
    Start-Sleep 4
    Anotar 'desinstala' (($c -eq 0) -and -not (Test-Path $exe)) "código $c"
    Anotar 'dados continuam' (Test-Path (Join-Path $dados 'marca.txt'))
    Anotar 'não inicia mais com o Windows' ($null -eq (Get-ItemProperty $run -ErrorAction SilentlyContinue).Noclip)
    Anotar 'sem atalho sobrando' (-not (Test-Path "$([Environment]::GetFolderPath('Desktop'))\Noclip.lnk"))
} catch {
    Anotar 'prova interrompida' $false $_.Exception.Message
}
[IO.File]::WriteAllLines("$prova\relatorio.tmp", [string[]]$linhas)
Move-Item "$prova\relatorio.tmp" "$prova\relatorio.txt"
'@
[IO.File]::WriteAllText((Join-Path $Pasta 'dentro.ps1'), $dentro, (New-Object Text.UTF8Encoding $true))

$wsb = @"
<Configuration>
  <Networking>Disable</Networking>
  <ClipboardRedirection>Disable</ClipboardRedirection>
  <AudioInput>Disable</AudioInput>
  <VideoInput>Disable</VideoInput>
  <MappedFolders><MappedFolder>
    <HostFolder>$Pasta</HostFolder><SandboxFolder>C:\prova</SandboxFolder><ReadOnly>false</ReadOnly>
  </MappedFolder></MappedFolders>
  <LogonCommand><Command>powershell.exe -NoProfile -ExecutionPolicy Bypass -File C:\prova\dentro.ps1</Command></LogonCommand>
</Configuration>
"@
$config = Join-Path $Pasta 'noclip.wsb'
[IO.File]::WriteAllText($config, $wsb)

$relatorio = Join-Path $Pasta 'relatorio.txt'
Start-Process -FilePath $Sandbox -ArgumentList "`"$config`"" -WindowStyle Minimized
try {
    $limite = (Get-Date).AddSeconds($PrazoSegundos)
    while (-not (Test-Path -LiteralPath $relatorio)) {
        if ((Get-Date) -gt $limite) {
            [Console]::Error.WriteLine("ERRO: sem relatório em $PrazoSegundos s.")
            exit 1
        }
        Start-Sleep -Milliseconds 500
    }
    $texto = [IO.File]::ReadAllLines($relatorio)
    $texto | ForEach-Object { Write-Host $_ }
    if ($texto -match '^ERRO') { exit 1 }
    Write-Host 'OK: instalador aprovado num Windows limpo.'
} finally {
    Get-Process -Name 'WindowsSandbox*' -ErrorAction SilentlyContinue | Stop-Process -Force
    Start-Sleep 2
    Remove-Item -LiteralPath $Pasta -Recurse -Force -ErrorAction SilentlyContinue
}
