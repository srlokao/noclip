param(
    [string]$Iscc = ''
)

$ErrorActionPreference = 'Stop'

$Raiz = Split-Path -Parent $PSScriptRoot
$LimiteInstaladorBytes = 5 * 1024 * 1024

function Falhar {
    param(
        [Parameter(Mandatory = $true)][string]$Etapa,
        [Parameter(Mandatory = $true)][string]$Detalhe,
        [int]$Codigo = 1
    )
    if ($Codigo -eq 0) {
        $Codigo = 1
    }
    [Console]::Error.WriteLine("ERRO na etapa '$Etapa': $Detalhe")
    exit $Codigo
}

function Ler-VersaoCargoToml {
    param(
        [Parameter(Mandatory = $true)][string]$CaminhoCargoToml
    )

    if (-not (Test-Path -LiteralPath $CaminhoCargoToml)) {
        throw "Arquivo não encontrado: $CaminhoCargoToml"
    }

    $emWorkspacePackage = $false
    foreach ($linha in [System.IO.File]::ReadAllLines($CaminhoCargoToml, [System.Text.Encoding]::UTF8)) {
        $limpa = $linha.Trim()
        if ($limpa -match '^\[(.+)\]$') {
            $emWorkspacePackage = ($Matches[1].Trim() -eq 'workspace.package')
            continue
        }
        if ($emWorkspacePackage -and $limpa -match '^version\s*=\s*"([^"]+)"') {
            return $Matches[1].Trim()
        }
    }

    throw "Campo 'version' não encontrado em [workspace.package] de $CaminhoCargoToml"
}

Push-Location $Raiz
try {
    $verificarScript = Join-Path $Raiz 'ferramentas\verificar.ps1'
    if (-not (Test-Path -LiteralPath $verificarScript)) {
        Falhar -Etapa 'Verificação' -Detalhe "script não encontrado: $verificarScript"
    }

    # Sem isto, o programa leva dentro dele o nome das pastas deste PC. A variável vale no lugar do
    # `.cargo/config.toml`, e por isso repete o `crt-static` de lá.
    $pastaCargo = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $env:USERPROFILE '.cargo' }
    $env:CARGO_ENCODED_RUSTFLAGS = @(
        '-C',
        'target-feature=+crt-static',
        "--remap-path-prefix=$pastaCargo=cargo",
        "--remap-path-prefix=$Raiz=noclip"
    ) -join [char]0x1f

    Write-Host '==> Executando verificar.ps1'
    & powershell.exe -NoProfile -ExecutionPolicy Bypass -File $verificarScript
    if ($LASTEXITCODE -ne 0) {
        Falhar -Etapa 'Verificação (verificar.ps1)' -Detalhe "verificar.ps1 falhou com código $LASTEXITCODE" -Codigo $LASTEXITCODE
    }

    Write-Host '==> Lendo versão do Cargo.toml'
    $cargoToml = Join-Path $Raiz 'Cargo.toml'
    try {
        $versaoCargo = Ler-VersaoCargoToml -CaminhoCargoToml $cargoToml
    } catch {
        Falhar -Etapa 'Versão do Cargo.toml' -Detalhe $_.Exception.Message
    }
    Write-Host "    Versão no Cargo.toml: $versaoCargo"

    $exePath = Join-Path $Raiz 'target\release\Noclip.exe'
    if (-not (Test-Path -LiteralPath $exePath)) {
        Falhar -Etapa 'Conferência de versão' -Detalhe "executável não encontrado: $exePath"
    }

    Write-Host '==> Conferindo versão gravada no Noclip.exe'
    $versionInfo = (Get-Item -LiteralPath $exePath).VersionInfo
    $versaoExeProduto = if ($null -ne $versionInfo.ProductVersion) { $versionInfo.ProductVersion.Trim() } else { '' }
    $versaoExeArquivo = if ($null -ne $versionInfo.FileVersion) { $versionInfo.FileVersion.Trim() } else { '' }
    Write-Host "    ProductVersion: '$versaoExeProduto' | FileVersion: '$versaoExeArquivo'"

    if ($versaoExeProduto -ne $versaoCargo -or $versaoExeArquivo -ne $versaoCargo) {
        Falhar -Etapa 'Conferência de versão' -Detalhe "versão no Noclip.exe (ProductVersion='$versaoExeProduto', FileVersion='$versaoExeArquivo') difere do Cargo.toml ('$versaoCargo')"
    }

    Write-Host '==> Conferindo que o Noclip.exe não leva as pastas deste PC'
    $latin1 = [System.Text.Encoding]::GetEncoding(28591)
    $conteudoExe = $latin1.GetString([System.IO.File]::ReadAllBytes($exePath))
    if ($conteudoExe.IndexOf($env:USERPROFILE, [StringComparison]::OrdinalIgnoreCase) -ge 0) {
        Falhar -Etapa 'Pastas deste PC' -Detalhe "o Noclip.exe tem dentro dele um caminho de '$env:USERPROFILE'"
    }

    $caminhoIscc = if ([string]::IsNullOrWhiteSpace($Iscc)) {
        Join-Path $Raiz 'ferramentas\inno\ISCC.exe'
    } else {
        $Iscc
    }

    if (-not (Test-Path -LiteralPath $caminhoIscc)) {
        $padrao = Join-Path $Raiz 'ferramentas\inno\ISCC.exe'
        Falhar -Etapa 'Compilador Inno Setup' -Detalhe "ISCC.exe não encontrado em '$caminhoIscc'. Coloque o Inno Setup 7.1.1+ em '$padrao' ou informe o caminho com -Iscc."
    }

    $iconePath = Join-Path $Raiz 'ferramentas\noclip.ico'
    if (-not (Test-Path -LiteralPath $iconePath)) {
        Falhar -Etapa 'Ícone' -Detalhe "arquivo não encontrado: $iconePath"
    }

    $issPath = Join-Path $Raiz 'ferramentas\noclip.iss'
    if (-not (Test-Path -LiteralPath $issPath)) {
        Falhar -Etapa 'Script do instalador' -Detalhe "arquivo não encontrado: $issPath"
    }

    $saidaDir = Join-Path $Raiz 'saida'
    if (-not (Test-Path -LiteralPath $saidaDir)) {
        [void](New-Item -ItemType Directory -Path $saidaDir -Force)
    }

    Write-Host "==> Compilando instalador com ISCC.exe ($caminhoIscc)"
    $argsIscc = @(
        "/DSourceExe=$exePath",
        "/DAppIconFile=$iconePath",
        "/DAppVersion=$versaoCargo",
        "/DOutputDirPath=$saidaDir",
        $issPath
    )

    $prevPreference = $ErrorActionPreference
    $ErrorActionPreference = 'Continue'
    $saidaIscc = & $caminhoIscc @argsIscc 2>&1
    $codigoIscc = $LASTEXITCODE
    $ErrorActionPreference = $prevPreference

    $avisos = New-Object System.Collections.ArrayList
    foreach ($item in $saidaIscc) {
        $texto = $item.ToString()
        Write-Host $texto
        if ($texto -match '(?i)^\s*Warning:') {
            [void]$avisos.Add($texto)
        }
    }

    if ($codigoIscc -ne 0) {
        Falhar -Etapa 'Inno Setup (ISCC.exe)' -Detalhe "ISCC.exe terminou com código $codigoIscc" -Codigo $codigoIscc
    }

    if ($avisos.Count -gt 0) {
        Falhar -Etapa 'Inno Setup (ISCC.exe)' -Detalhe ("ISCC.exe emitiu {0} aviso(s), tratados como erro: {1}" -f $avisos.Count, ($avisos -join ' | '))
    }

    $setupPath = Join-Path $saidaDir 'Noclip-Setup.exe'
    if (-not (Test-Path -LiteralPath $setupPath)) {
        Falhar -Etapa 'Instalador gerado' -Detalhe "arquivo esperado não encontrado: $setupPath"
    }

    $tamanhoInstalador = (Get-Item -LiteralPath $setupPath).Length
    $tamanhoInstaladorMb = [Math]::Round($tamanhoInstalador / 1MB, 3)
    Write-Host "==> Instalador gerado: $setupPath"
    Write-Host "    Tamanho: $tamanhoInstalador bytes ($tamanhoInstaladorMb MB; limite: 5 MB)"

    if ($tamanhoInstalador -gt $LimiteInstaladorBytes) {
        Falhar -Etapa 'Tamanho do instalador' -Detalhe "Noclip-Setup.exe tem $tamanhoInstalador bytes ($tamanhoInstaladorMb MB), acima do limite de 5 MB ($LimiteInstaladorBytes bytes)"
    }

    $hash = (Get-FileHash -LiteralPath $setupPath -Algorithm SHA256).Hash
    Write-Host "    SHA-256: $hash"
    Write-Host 'OK: empacotamento concluído.'
    exit 0
} finally {
    Pop-Location
}
