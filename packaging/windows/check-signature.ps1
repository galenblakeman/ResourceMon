# Fails unless each file has a valid signature of the owner, with a timestamp.
param([Parameter(Mandatory, ValueFromRemainingArguments)][string[]]$Files)
$ErrorActionPreference = 'Stop'

foreach ($file in $Files) {
    $signature = Get-AuthenticodeSignature -LiteralPath $file
    if ($signature.Status -ne 'Valid') { throw "${file}: $($signature.Status), $($signature.StatusMessage)" }
    $publisher = $signature.SignerCertificate.GetNameInfo('SimpleName', $false)
    if ($publisher -cne 'Galen Blakeman') { throw "$file is signed by $publisher" }
    if (!$signature.TimeStamperCertificate) { throw "$file has no timestamp" }
    Write-Host "$file is signed by $publisher"
}
