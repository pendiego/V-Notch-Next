# Builds the updater assets for one release: <installer>.sha256, <installer>.manifest.json and
# <installer>.manifest.sig (ECDSA P-256 / SHA-256, IEEE-P1363) next to the installer file.
# The private key (PKCS#8 PEM) comes from -KeyPem or the UPDATE_SIGNING_KEY environment variable.
param(
    [Parameter(Mandatory)][string]$Installer,
    [Parameter(Mandatory)][string]$Version,
    [string]$KeyPem = $env:UPDATE_SIGNING_KEY,
    [string]$PublicKeyPath = (Join-Path $PSScriptRoot '../../Security/update-public-key.pem')
)
$ErrorActionPreference = 'Stop'
if (-not $KeyPem) { throw 'no signing key: set UPDATE_SIGNING_KEY or pass -KeyPem' }

$file = Get-Item -LiteralPath $Installer
$sha = (Get-FileHash -LiteralPath $file.FullName -Algorithm SHA256).Hash.ToLowerInvariant()
$sumName = "$($file.Name).sha256"
[IO.File]::WriteAllText((Join-Path $file.DirectoryName $sumName), "$sha  $($file.Name)`n", [Text.UTF8Encoding]::new($false))

$manifest = [ordered]@{
    SchemaVersion = 1
    Version       = $Version
    InstallerName = $file.Name
    Size          = $file.Length
    Sha256        = $sha
} | ConvertTo-Json -Compress
$payload = [Text.UTF8Encoding]::new($false).GetBytes($manifest)

$ecdsa = [Security.Cryptography.ECDsa]::Create()
$ecdsa.ImportFromPem($KeyPem)

# The app trusts only the public key embedded at build time: refuse a key that does not match it.
$embedded = [Security.Cryptography.ECDsa]::Create()
$embedded.ImportFromPem((Get-Content -Raw -LiteralPath $PublicKeyPath))
if ($ecdsa.ExportSubjectPublicKeyInfoPem().Trim() -ne $embedded.ExportSubjectPublicKeyInfoPem().Trim()) {
    throw 'UPDATE_SIGNING_KEY does not match Security/update-public-key.pem'
}
$signature = $ecdsa.SignData($payload, [Security.Cryptography.HashAlgorithmName]::SHA256,
    [Security.Cryptography.DSASignatureFormat]::IeeeP1363FixedFieldConcatenation)
if ($signature.Length -ne 64) { throw "unexpected signature length $($signature.Length)" }
if (-not $embedded.VerifyData($payload, $signature, [Security.Cryptography.HashAlgorithmName]::SHA256,
        [Security.Cryptography.DSASignatureFormat]::IeeeP1363FixedFieldConcatenation)) {
    throw 'signature does not verify against the embedded public key'
}

[IO.File]::WriteAllBytes((Join-Path $file.DirectoryName "$($file.Name).manifest.json"), $payload)
[IO.File]::WriteAllBytes((Join-Path $file.DirectoryName "$($file.Name).manifest.sig"), $signature)
Write-Host "signed $($file.Name) $Version sha256=$sha"
