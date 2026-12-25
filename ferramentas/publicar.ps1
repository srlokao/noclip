param(
    [string]$Exe = "$PSScriptRoot\..\saida\Noclip.exe",
    [string]$Saida = "$PSScriptRoot\..\saida\publicar",
    [Parameter(Mandatory = $true)][string]$Chave,
    [switch]$CriarChave
)

$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Security
$Chave = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Chave)
$Escopo = [Security.Cryptography.DataProtectionScope]::CurrentUser
$Formato = [Security.Cryptography.CngKeyBlobFormat]::EccPrivateBlob

if ($CriarChave) {
    $Raiz = (Split-Path -Parent $PSScriptRoot) + '\'
    $Pasta = Get-Item -LiteralPath (Split-Path -Parent $Chave)
    while ($Pasta) {
        if (($Pasta.FullName + '\') -ieq $Raiz -or ($Pasta.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
            throw 'Escolha uma pasta fora do repositório e sem links.'
        }
        $Pasta = $Pasta.Parent
    }
    if (Test-Path -LiteralPath $Chave) { throw 'O arquivo da chave já existe.' }
    $Opcoes = New-Object Security.Cryptography.CngKeyCreationParameters
    $Opcoes.ExportPolicy = [Security.Cryptography.CngExportPolicies]::AllowPlaintextExport
    $Par = [Security.Cryptography.CngKey]::Create([Security.Cryptography.CngAlgorithm]::ECDsaP256, [System.Management.Automation.Language.NullString]::Value, $Opcoes)
    try {
        $Protegida = [Security.Cryptography.ProtectedData]::Protect($Par.Export($Formato), $null, $Escopo)
        $Arquivo = [IO.File]::Open($Chave, [IO.FileMode]::CreateNew)
        try { $Arquivo.Write($Protegida, 0, $Protegida.Length) } finally { $Arquivo.Dispose() }
        $Publica = $Par.Export([Security.Cryptography.CngKeyBlobFormat]::EccPublicBlob)
        [BitConverter]::ToString($Publica, 8).Replace('-', '').ToLowerInvariant()
    } finally { $Par.Dispose() }
    return
}

$Versao = (Get-Item -LiteralPath $Exe).VersionInfo.ProductVersion
if ($Versao -cnotmatch '\A(0|[1-9][0-9]*)(\.(0|[1-9][0-9]*)){2}\z') { throw 'Versão inválida.' }
$Nome = "Noclip-$Versao.exe"
$Saida = [IO.Directory]::CreateDirectory($ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Saida)).FullName
$Destino = Join-Path $Saida $Nome
$Privada = [Security.Cryptography.ProtectedData]::Unprotect([IO.File]::ReadAllBytes($Chave), $null, $Escopo)
$Par = [Security.Cryptography.CngKey]::Import($Privada, $Formato)
try {
    $Assinador = [Security.Cryptography.ECDsaCng]::new($Par)
    $Assinador.HashAlgorithm = [Security.Cryptography.CngAlgorithm]::Sha256
    Copy-Item -LiteralPath $Exe -Destination $Destino -Force
    $Tamanho = (Get-Item -LiteralPath $Destino).Length
    if ($Tamanho -lt 1 -or $Tamanho -gt 50MB) { throw 'Tamanho inválido.' }
    $Hash = (Get-FileHash -LiteralPath $Destino -Algorithm SHA256).Hash.ToLowerInvariant()
    $Json = [ordered]@{versao=$Versao; arquivo=$Nome; tamanho=$Tamanho; sha256=$Hash} | ConvertTo-Json -Compress
    $Bytes = [Text.Encoding]::UTF8.GetBytes($Json)
    $Sig = $Assinador.SignData($Bytes)
    if (!$Assinador.VerifyData($Bytes, $Sig)) { throw 'Falha ao conferir a assinatura.' }
    $Manifesto = Join-Path $Saida 'atualizacao.json'
    [IO.File]::WriteAllBytes($Manifesto, $Bytes)
    [IO.File]::WriteAllText("$Manifesto.sig", [Convert]::ToBase64String($Sig))
} finally {
    if ($Assinador) { $Assinador.Dispose() }
    $Par.Dispose()
}

