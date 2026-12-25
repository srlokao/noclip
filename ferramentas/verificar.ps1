$ErrorActionPreference = 'Stop'

$Raiz = Split-Path -Parent $PSScriptRoot
$LimiteBytes = 6 * 1024 * 1024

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

function Executar-Cargo {
    param(
        [Parameter(Mandatory = $true)][string]$Etapa,
        [Parameter(Mandatory = $true)][string[]]$Argumentos
    )
    Write-Host "==> $Etapa"
    & cargo @Argumentos
    if ($LASTEXITCODE -ne 0) {
        Falhar -Etapa $Etapa -Detalhe "cargo terminou com código $LASTEXITCODE" -Codigo $LASTEXITCODE
    }
}

function Obter-DllsImportadasPE {
    param(
        [Parameter(Mandatory = $true)][string]$CaminhoExe
    )

    $bytes = [System.IO.File]::ReadAllBytes($CaminhoExe)
    if ($bytes.Length -lt 64 -or $bytes[0] -ne 0x4D -or $bytes[1] -ne 0x5A) {
        throw "Arquivo não tem assinatura MZ válida."
    }

    $peOffset = [BitConverter]::ToInt32($bytes, 0x3C)
    if ($peOffset -lt 0 -or ($peOffset + 24) -gt $bytes.Length) {
        throw "Deslocamento do cabeçalho PE inválido."
    }
    if ($bytes[$peOffset] -ne 0x50 -or $bytes[$peOffset + 1] -ne 0x45 -or $bytes[$peOffset + 2] -ne 0 -or $bytes[$peOffset + 3] -ne 0) {
        throw "Assinatura PE não encontrada."
    }

    $numSecoes = [BitConverter]::ToUInt16($bytes, $peOffset + 6)
    $tamOptHeader = [BitConverter]::ToUInt16($bytes, $peOffset + 20)
    $optOffset = $peOffset + 24
    $magic = [BitConverter]::ToUInt16($bytes, $optOffset)

    if ($magic -eq 0x20B) {
        # PE32+ (64 bits): DataDirectory começa em optOffset + 112
        $dataDirOffset = $optOffset + 112
    } elseif ($magic -eq 0x10B) {
        # PE32 (32 bits): DataDirectory começa em optOffset + 96
        $dataDirOffset = $optOffset + 96
    } else {
        throw ("Formato de cabeçalho opcional PE desconhecido: 0x{0:X}" -f $magic)
    }

    # Entrada 1 da DataDirectory é a tabela de importação (8 bytes cada entrada)
    $importRva = [BitConverter]::ToUInt32($bytes, $dataDirOffset + 8)
    $importSize = [BitConverter]::ToUInt32($bytes, $dataDirOffset + 12)

    if ($importRva -eq 0 -or $importSize -eq 0) {
        return @()
    }

    $secoesOffset = $optOffset + $tamOptHeader
    $secoes = New-Object System.Collections.ArrayList
    for ($i = 0; $i -lt $numSecoes; $i++) {
        $off = $secoesOffset + ($i * 40)
        $virtSize = [BitConverter]::ToUInt32($bytes, $off + 8)
        $virtAddr = [BitConverter]::ToUInt32($bytes, $off + 12)
        $rawSize = [BitConverter]::ToUInt32($bytes, $off + 16)
        $rawPtr = [BitConverter]::ToUInt32($bytes, $off + 20)
        [void]$secoes.Add([PSCustomObject]@{
            VirtualAddress   = [uint64]$virtAddr
            Span             = [uint64]([Math]::Max($virtSize, $rawSize))
            PointerToRawData = [uint64]$rawPtr
        })
    }

    $rvaParaOffset = {
        param([uint64]$rva)
        foreach ($s in $secoes) {
            if ($rva -ge $s.VirtualAddress -and $rva -lt ($s.VirtualAddress + $s.Span)) {
                return [int]($s.PointerToRawData + ($rva - $s.VirtualAddress))
            }
        }
        return -1
    }

    $importOffset = & $rvaParaOffset ([uint64]$importRva)
    if ($importOffset -lt 0) {
        throw "Não foi possível mapear o RVA da tabela de importação."
    }

    $dlls = New-Object System.Collections.ArrayList
    $pos = $importOffset
    while (($pos + 20) -le $bytes.Length) {
        $origFirstThunk = [BitConverter]::ToUInt32($bytes, $pos)
        $timeDateStamp = [BitConverter]::ToUInt32($bytes, $pos + 4)
        $forwarderChain = [BitConverter]::ToUInt32($bytes, $pos + 8)
        $nameRva = [BitConverter]::ToUInt32($bytes, $pos + 12)
        $firstThunk = [BitConverter]::ToUInt32($bytes, $pos + 16)

        if ($origFirstThunk -eq 0 -and $timeDateStamp -eq 0 -and $forwarderChain -eq 0 -and $nameRva -eq 0 -and $firstThunk -eq 0) {
            break
        }

        $nameOffset = & $rvaParaOffset ([uint64]$nameRva)
        if ($nameOffset -lt 0 -or $nameOffset -ge $bytes.Length) {
            throw "RVA de nome de DLL inválido na tabela de importação."
        }

        $fim = $nameOffset
        while ($fim -lt $bytes.Length -and $bytes[$fim] -ne 0) {
            $fim++
        }
        $nomeDll = [System.Text.Encoding]::ASCII.GetString($bytes, $nameOffset, $fim - $nameOffset)
        [void]$dlls.Add($nomeDll)
        $pos += 20
    }

    return ,$dlls.ToArray()
}

Push-Location $Raiz
try {
    Executar-Cargo -Etapa 'Formatação (cargo fmt --check)' -Argumentos @('fmt', '--check')
    Executar-Cargo -Etapa 'Clippy (cargo clippy)' -Argumentos @('clippy', '--workspace', '--all-targets', '--locked', '--', '-D', 'warnings')
    Executar-Cargo -Etapa 'Testes (cargo test)' -Argumentos @('test', '--workspace', '--locked')
    Executar-Cargo -Etapa 'Compilação release (cargo build --release)' -Argumentos @('build', '--release', '--locked')

    $exePath = Join-Path $Raiz 'target\release\Noclip.exe'
    if (-not (Test-Path -LiteralPath $exePath)) {
        Falhar -Etapa 'Tamanho do executável' -Detalhe "arquivo não encontrado em $exePath"
    }

    Write-Host "==> Tamanho do Noclip.exe"
    $tamanho = (Get-Item -LiteralPath $exePath).Length
    $tamanhoMb = [Math]::Round($tamanho / 1MB, 3)
    Write-Host "    Tamanho: $tamanho bytes ($tamanhoMb MB; limite: 6 MB)"
    if ($tamanho -gt $LimiteBytes) {
        Falhar -Etapa 'Tamanho do executável' -Detalhe "Noclip.exe tem $tamanho bytes ($tamanhoMb MB), acima do limite de 6 MB ($LimiteBytes bytes)"
    }

    Write-Host "==> Tabela de importação PE (sem VCRUNTIME140.dll)"
    try {
        $dlls = Obter-DllsImportadasPE -CaminhoExe $exePath
    } catch {
        Falhar -Etapa 'Tabela de importação PE' -Detalhe $_.Exception.Message
    }

    if ($dlls.Count -eq 0) {
        Falhar -Etapa 'Tabela de importação PE' -Detalhe 'nenhuma DLL importada encontrada; leitura do cabeçalho PE pode estar incorreta'
    }

    Write-Host ("    DLLs importadas ({0}): {1}" -f $dlls.Count, ($dlls -join ', '))
    $proibidas = @($dlls | Where-Object { $_ -imatch '^VCRUNTIME140' })
    if ($proibidas.Count -gt 0) {
        Falhar -Etapa 'Tabela de importação PE' -Detalhe ("Noclip.exe importa biblioteca proibida: {0}" -f ($proibidas -join ', '))
    }

    Write-Host "==> Execução (Noclip.exe --conferir)"
    $proc = Start-Process -FilePath $exePath -ArgumentList '--conferir' -NoNewWindow -Wait -PassThru
    if ($proc.ExitCode -ne 0) {
        Falhar -Etapa 'Execução (Noclip.exe --conferir)' -Detalhe "retornou código $($proc.ExitCode) (esperado 0)" -Codigo $proc.ExitCode
    }
    Write-Host "    Código de saída: $($proc.ExitCode)"

    Write-Host "OK: todas as etapas passaram."
    exit 0
} finally {
    Pop-Location
}
