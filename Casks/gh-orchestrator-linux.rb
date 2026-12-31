# The Linux cask. script/package_manifests.py fills the marks. It is live only
# when a filled copy is in Casks/, because this repository is the tap.
cask "gh-orchestrator-linux" do
  version "0.9.14"
  sha256 "092f3754cc33e73db2030ed3f3fcd435cd069d6b1348e4227e29adacb0d17294"

  url "https://github.com/ipavlidakis/gh-orchestrator/releases/download/#{version}/GHOrchestrator-#{version}-linux-x86_64.tar.gz"
  name "GHOrchestrator"
  desc "Dashboard for your GitHub pull requests (preview)"
  homepage "https://github.com/ipavlidakis/gh-orchestrator"

  livecheck do
    url :url
    strategy :github_latest
  end

  depends_on :linux
  depends_on arch: :x86_64
  depends_on formula: "gh"

  app_id = "com.ipavlidakis.GHOrchestrator"
  root = "GHOrchestrator-#{version}"
  data = "#{Dir.home}/.local/share"

  binary "#{root}/GHOrchestrator"
  artifact "#{root}/share/applications/#{app_id}.desktop", target: "#{data}/applications/#{app_id}.desktop"
  [16, 32, 64, 128, 256, 512].each do |size|
    icon = "icons/hicolor/#{size}x#{size}/apps/#{app_id}.png"
    artifact "#{root}/share/#{icon}", target: "#{data}/#{icon}"
  end

  # A desktop session often does not have Homebrew in its PATH.
  preflight_steps do
    inreplace "GHOrchestrator-#{version}/share/applications/com.ipavlidakis.GHOrchestrator.desktop",
              "Exec=GHOrchestrator", "Exec=#{HOMEBREW_PREFIX}/bin/GHOrchestrator", base: :staged_path
  end

  # "Start at login" of this install. An uninstall removes it. An upgrade runs the
  # uninstall of the old version too, so keep a copy and put it back. An entry
  # that starts another install stays.
  # ponytail: the default XDG_CONFIG_HOME only; a step cannot read the variable.
  uninstall_preflight_steps do
    if_path_exists ".config/autostart/GHOrchestrator.desktop", base: :home do
      copy ".config/autostart/GHOrchestrator.desktop", "autostart", source_base: :home, target_base: :temp
      remove ".config/autostart/GHOrchestrator.desktop", base: :home,
             content_contains: "Exec=\"#{HOMEBREW_PREFIX}/bin/GHOrchestrator\""
    end
  end
  postflight_steps do
    if_path_exists "autostart", base: :temp do
      unless_path_exists ".config/autostart/GHOrchestrator.desktop", base: :home do
        copy "autostart", ".config/autostart/GHOrchestrator.desktop", source_base: :temp, target_base: :home
      end
    end
  end

  caveats <<~CAVEATS
    Preview. The system, not Homebrew, must supply a Vulkan driver, one font,
    xdg-utils and the Wayland and X11 libraries. On Ubuntu 24.04:
      sudo apt install libwayland-client0 libxcb1 libxkbcommon0 libxkbcommon-x11-0 \\
        libvulkan1 mesa-vulkan-drivers fonts-dejavu-core xdg-utils
    Sign in to GitHub CLI before you start the app: gh auth login
  CAVEATS
end
