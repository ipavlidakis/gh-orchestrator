# Install, update, remove and known limits

Windows and Linux are a preview, for x86_64. Every install needs
[GitHub CLI](https://cli.github.com) 2.17 or later, signed in with `gh auth login`.

The files below are on the
[latest release](https://github.com/ipavlidakis/gh-orchestrator/releases/latest).
`<tag>` is the version in their names.

## Supported systems

| System | Supported | Not supported yet |
| --- | --- | --- |
| macOS | 15 or later, Apple Silicon and Intel | |
| Windows (preview) | x86_64 | ARM builds |
| Linux (preview) | x86_64, Ubuntu 24.04 or later, with Vulkan | Ubuntu 22.04, Debian 12, ARM builds |

## macOS

Install with Homebrew as in the [README](../README.md#install), or open the
`.dmg` and move the app to Applications. The app can update itself
(**Check for Updates**).

```bash
# Update. --greedy includes apps that can update themselves.
brew update
brew upgrade --cask --greedy ipavlidakis/gh-orchestrator/gh-orchestrator

# Remove. Your settings stay.
brew uninstall --cask ipavlidakis/gh-orchestrator/gh-orchestrator
```

## Windows

With Scoop, which also installs `gh`. Quit the app before you update or remove it.

```powershell
scoop update
scoop update gh-orchestrator
scoop uninstall gh-orchestrator
```

Without Scoop:

1. Install `gh`.
2. Download `GHOrchestrator-<tag>-windows-x86_64.zip`. To check it, compare
   `Get-FileHash .\GHOrchestrator-<tag>-windows-x86_64.zip -Algorithm SHA256`
   with `GHOrchestrator-<tag>-checksums.txt`.
3. Unzip to a folder that you keep. "Start at login" stores that path.
4. Start `GHOrchestrator.exe`. The app is not signed, so Windows shows
   "Windows protected your PC": select **More info**, then **Run anyway**.

To remove it, turn off "Start at login", quit the app and delete its folder.
Notifications leave one registry key, which you can delete:
`HKCU\Software\Classes\AppUserModelId\com.ipavlidakis.GHOrchestrator`.

Windows 11 puts a new tray icon in the overflow area.

## Linux

With Homebrew, which also installs `gh`. The system must supply a Vulkan driver,
fonts, `xdg-utils` and the libraries that the install message lists.

```bash
brew update
brew upgrade --cask gh-orchestrator-linux
brew uninstall --cask gh-orchestrator-linux
```

With the Debian package:

```bash
sha256sum -c --ignore-missing GHOrchestrator-<tag>-checksums.txt
sudo apt install ./gh-orchestrator_<tag>_amd64.deb
sudo apt remove gh-orchestrator
```

With the archive, `GHOrchestrator-<tag>-linux-x86_64.tar.gz`, unpack it and
follow its `README.txt`.

GNOME needs a tray extension to show the icon. Without a tray the window opens
at once, and closing it quits the app.

## Known limits of the preview

- The Windows and Linux apps do not update themselves. They show a notice when a
  new version exists.
- They trust the certificate roots that they carry and use no proxy. A network
  with its own certificate authority is not supported yet.
- Black window on a Linux computer without a usable GPU, for example in a
  virtual machine, **only on X11**: install `libegl1` and `libgl1-mesa-dri` and
  start the app with `VK_ICD_FILENAMES=/nonexistent`, which makes it draw with
  OpenGL. Do not set it on Wayland: there the windows do not open with it.
- Videos in a pull request open in the browser, and text fields have no spelling
  check.
