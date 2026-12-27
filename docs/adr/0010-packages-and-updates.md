# 0010: One package for each system, and updates signed with a key of our own

Status: accepted by the owner in principle, 25 December 2026. 8.0.0 is the first published version.

## Context

WinMon has an installer for each of its three programs, and updates itself from GitHub Releases with a signed list of files.

## Decision

- **One package with all programs.** Windows: an Inno Setup installer for one user, without administrator rights. The
  service only lies beside the app until Preferences installs it. Linux: a Debian package and an archive. macOS: an app, with the
  command line and the MCP server inside it.
- **The C runtime is part of the Windows programs** (`.cargo/config.toml`), so that they start on a new computer.
- **An update is trusted because of our signature**, not because of where it came from. The key's public half is compiled into
  released programs. The signature covers the file and its name, which has the version and processor, so an older installer
  cannot pass as a newer one. The format is minisign's: its checking library is small and has no dependencies.
- **A program built from source has no key**, and so never looks for updates by itself and never installs one.
- **The Windows installer's copy and the Mac app update themselves**, from the app or with `resourcemon update --install`, and only
  after the user asks. Elsewhere the app names the new version and opens the page. The Mac app was added on 27 December 2026.
- **On a Mac the app replaces itself**, without Sparkle. It checks our signature, unpacks beside the old app, has `codesign` check
  Apple's, and lets the two change places in one step. Sparkle would need a bridge to Objective-C, a second key, a feed for each
  processor and windows of its own. It could ask for an administrator's password; we open the page when the folder is not writable.
- **The daily question to GitHub** is on at first, as in WinMon, and can be turned off. It has only the version of ResourceMon in it.
- **The workflow publishes nothing.** Publishing is a command that the owner runs.

## Consequences

- A lost key means that installed copies can never be updated again. A stolen one lets the thief write updates.
- The updating works only while the releases are public.
- Windows packages are also signed with the owner's certificate in Azure, before the update signature, which covers the finished
  file. The Mac app is signed with the owner's certificate from Apple and notarized. MacMon uses the same certificate and key, so
  revoking one stops both.
- The installer cannot remove the service, which needs administrator rights. It says so before it uninstalls.
