# Making a release

Nothing is published automatically. The workflow "Packages" builds, installs, runs and removes the packages on the six systems
and keeps them for a week. Publishing is a step of its own, by hand.

## Once

1. **A key for updates.** On your own computer, not in this repository:

   ```sh
   cargo install rsign2 --version 0.7.0 --locked
   rsign generate -W -E -p resourcemon.pub -s resourcemon.key
   ```

   Keep a copy of `resourcemon.key` in a safe place. Whoever has it can make an update that every copy accepts. Without it no
   installed copy can be updated any more.
2. In GitHub, make the environment `release`, limited to the branch `main`. Give it the secret `RESOURCEMON_SIGNING_KEY` with the
   contents of `resourcemon.key`. Give the repository the variable `RESOURCEMON_UPDATE_KEY` with the second line of
   `resourcemon.pub`.
3. **The certificate for Windows** is in Azure Artifact Signing, in the account and profile that WinMon uses. The job
   `sign-windows` signs the programs, the installer and its uninstaller. It needs:

   - an app registration in Microsoft Entra with the role "Artifact Signing Certificate Profile Signer", and a federated
     credential for `repo:galenblakeman@4369241/ResourceMon@1510762404:environment:release`. The numbers are GitHub's IDs of the
     owner and the repository;
   - the secrets `AZURE_CLIENT_ID`, `AZURE_TENANT_ID` and `AZURE_SUBSCRIPTION_ID` in the environment `release`.

   Windows can still warn about a new installer until enough people have used it.
4. **The certificate and the notary key for macOS**, without which it refuses to open a downloaded app. Both are the ones that
   MacMon uses, so revoking one stops both projects. The job `sign-macos` signs the app that was tested, has Apple notarize it,
   and packs it again. It needs in the environment `release`:

   | Name | Value |
   | --- | --- |
   | Secret `APPLE_CERTIFICATE_P12_BASE64` | The certificate "Developer ID Application" with its private key, exported with a password, as Base64 |
   | Secret `APPLE_CERTIFICATE_PASSWORD` | The password of that export |
   | Secret `APPLE_NOTARY_KEY_ID` | The ID of a team key from App Store Connect with the role Developer |
   | Secret `APPLE_NOTARY_ISSUER_ID` | The issuer ID above the list of these keys |
   | Secret `APPLE_NOTARY_PRIVATE_KEY` | The contents of that key's `.p8` file |
   | Variable `DEVELOPER_ID_APPLICATION` | The full name of the certificate |

   Keep a copy of the `.p8` file, because Apple gives it only once, and delete the exported certificate. The certificate ends on
   6 January 2028. Versions signed before then keep working, because their signatures have a timestamp.

   To sign on your own Mac, name the certificate in `SIGN_AS`, and for notarizing the saved credentials in `NOTARY_PROFILE`: see
   `packaging/macos/sign.sh`.

Programs look for updates in the releases of `galenblakeman/ResourceMon`, which must stay public for that.
Windows copies need the installer and its `.minisig` in the release, and Mac copies the ZIP and its `.minisig`.
Mac copies up to 8.3.0 cannot install updates, and need one more download by hand.

## Each time

1. Raise `version` in `Cargo.toml`, run `cargo check`, name the version in `README.md`, commit and push.
2. Start the workflow "Packages" on `main`, and wait until each system is green.
3. Download the result and try the installer over the older version, on a Mac the app:

   ```sh
   gh run download <run> --name signed-packages --dir release
   ```
4. Publish. From this moment, installed copies offer the version:

   ```sh
   gh release create v8.6.0 release/* --target <commit of the run> --title "ResourceMon 8.6.0" --notes-file notes.md
   ```

5. For WinGet and Homebrew, write their files from the same packages, after the release is public:

   ```sh
   packaging/manifests.sh 8.6.0 release target/manifests
   winget validate --manifest target/manifests/winget/manifests/g/GalenBlakeman/ResourceMon/8.6.0
   ```

   The first folder goes into a pull request to `microsoft/winget-pkgs`, and `Casks/resourcemon.rb` into the owner's Homebrew
   tap. Homebrew needs an app that is signed and notarized.

The tag must be `v` and three numbers. A draft or a pre-release is not offered to anyone.
