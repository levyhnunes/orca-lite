cask "orca-lite" do
  version "0.2.0"
  sha256 "beb2c389d2ecdd00eeda6013fbd4e84a4fb3a8be80fe445243b1936181adde8e"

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
