cask "orca-lite" do
  version "0.3.0"
  sha256 "7b05d17e0e6fb3e374a002d53dd1f6c2d6d9e6860103b8617e0d8d25b6cc726e"

  url "https://github.com/levyhnunes/orca-lite/releases/download/v#{version}/Orca.Lite_#{version}_aarch64.dmg"
  name "Orca Lite"
  desc "Lightweight desktop workspace, tabbed terminal, and Git Worktree manager"
  homepage "https://github.com/levyhnunes/orca-lite"

  livecheck do
    url :url
    strategy :github_latest
  end

  depends_on arch: :arm64

  app "Orca Lite.app"

  postflight_steps do
    run "/usr/bin/xattr",
        args:         ["-dr", "com.apple.quarantine", "{{appdir}}/Orca Lite.app"],
        must_succeed: false
  end

  zap trash: [
    "~/Library/Application Support/dev.arcadesunlabs.orca-lite",
    "~/Library/Caches/dev.arcadesunlabs.orca-lite",
    "~/Library/Preferences/dev.arcadesunlabs.orca-lite.plist",
    "~/Library/WebKit/dev.arcadesunlabs.orca-lite",
  ]
end
