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
3. **Certificates of the systems**, which updates do not need, but people do: without one, Windows warns before the first
   start of the installer and macOS refuses to open the app. `packaging/macos/build.sh` signs with a certificate that `SIGN_AS`
   names. Notarizing, and signing for Windows, are not set up.

Programs look for updates in the releases of `galenblakeman/ResourceMon`. While that repository is private they find none.

## Each time

1. Raise `version` in `Cargo.toml`, run `cargo check`, commit and push.
2. Start the workflow "Packages" on `main`, and wait until each system is green.
3. Download the result and try the installer over the older version:

   ```sh
   gh run download <run> --name signed-packages --dir release
   ```
4. Publish. From this moment, installed copies offer the version:

   ```sh
   gh release create v7.2.0 release/* --title "ResourceMon 7.2.0" --notes-file notes.md
   ```

5. For WinGet and Homebrew, write their files from the same packages, after the release is public:

   ```sh
   packaging/manifests.sh 7.2.0 release target/manifests
   winget validate --manifest target/manifests/winget/manifests/g/GalenBlakeman/ResourceMon/7.2.0
   ```

   The first folder goes into a pull request to `microsoft/winget-pkgs`, and `Casks/resourcemon.rb` into the owner's Homebrew
   tap. Homebrew needs an app that is signed and notarized.

The tag must be `v` and three numbers. A draft or a pre-release is not offered to anyone.
