GHOrchestrator for Linux (preview), x86_64.

Needs: Ubuntu 24.04 or later, with Vulkan, and gh (signed in).
Ubuntu 22.04 and Debian 12 are not supported yet. Without a GPU, for example in
a virtual machine, the window can stay black there. Only for a black window on a
computer without a usable GPU: install libegl1 and libgl1-mesa-dri, and start
the app with OpenGL:
  VK_ICD_FILENAMES=/nonexistent ~/.local/bin/GHOrchestrator
Packages: libwayland-client0 libxcb1 libxkbcommon0 libxkbcommon-x11-0 libvulkan1,
a Vulkan driver (mesa-vulkan-drivers), one font and xdg-utils.

Install for your user, from this folder:
  install -Dm755 GHOrchestrator ~/.local/bin/GHOrchestrator
  cp -R share/. ~/.local/share/
~/.local/bin must be in your PATH.
