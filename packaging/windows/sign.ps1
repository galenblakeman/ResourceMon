# Signs programs with the owner's certificate in Azure and checks the result. Needs PowerShell 7, the module ArtifactSigning, and
# Azure CLI signed in. Inno Setup calls it too, for the installer and its uninstaller: see .github/workflows/release.yml.
param([Parameter(Mandatory, ValueFromRemainingArguments)][string[]]$Files)
$ErrorActionPreference = 'Stop'

foreach ($file in (Resolve-Path -LiteralPath $Files).Path) {
    $options = @{
        Endpoint = 'https://eus.codesigning.azure.net/'
        CodeSigningAccountName = 'galenwinmonsigning'
        CertificateProfileName = 'WinMonPublic'
        Files = $file
        FileDigest = 'SHA256'
        # Without a timestamp, a signature ends with its certificate, after three days.
        TimestampRfc3161 = 'http://timestamp.acs.microsoft.com'
        TimestampDigest = 'SHA256'
        Description = 'ResourceMon'
        DescriptionUrl = 'https://github.com/galenblakeman/ResourceMon'
        # Only the identity that Azure CLI signed in with, never another one that the computer happens to have.
        ExcludeEnvironmentCredential = $true
        ExcludeWorkloadIdentityCredential = $true
        ExcludeManagedIdentityCredential = $true
        ExcludeSharedTokenCacheCredential = $true
        ExcludeVisualStudioCredential = $true
        ExcludeVisualStudioCodeCredential = $true
        ExcludeAzurePowerShellCredential = $true
        ExcludeAzureDeveloperCliCredential = $true
        ExcludeInteractiveBrowserCredential = $true
    }
    Invoke-ArtifactSigning @options | Out-Host
    & "$PSScriptRoot\check-signature.ps1" $file
}
