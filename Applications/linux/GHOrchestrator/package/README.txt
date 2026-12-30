GHOrchestrator for Linux (preview), x86_64.

Needs: Ubuntu 22.04, Debian 12 or later, with Vulkan, and gh (signed in).
Packages: libfontconfig1 libfreetype6 libwayland-client0 libxcb1 libx11-xcb1
libxcb-randr0 libxcb-xfixes0 libxkbcommon0 libxkbcommon-x11-0 libvulkan1,
a Vulkan driver (mesa-vulkan-drivers), one font and xdg-utils.

Install for your user, from this folder:
  install -Dm755 GHOrchestrator ~/.local/bin/GHOrchestrator
  cp -R share/. ~/.local/share/
~/.local/bin must be in your PATH.
