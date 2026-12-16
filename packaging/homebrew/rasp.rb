class Rasp < Formula
  desc "Policy checks, formatters, linters and type checkers in one fast binary"
  homepage "https://rasp.pulkit.page"
  license "MIT"

  livecheck do
    url :stable
    strategy :github_latest
  end

  on_macos do
    on_arm do
      url "https://github.com/pulkitxm/rasp/releases/download/v@VERSION@/rasp-aarch64-apple-darwin.tar.xz",
          verified: "github.com/pulkitxm/rasp/"
      sha256 "@SHA256_MACOS_AARCH64@"
    end
    on_intel do
      url "https://github.com/pulkitxm/rasp/releases/download/v@VERSION@/rasp-x86_64-apple-darwin.tar.xz",
          verified: "github.com/pulkitxm/rasp/"
      sha256 "@SHA256_MACOS_X86_64@"
    end
  end

  on_linux do
    on_arm do
      url "https://github.com/pulkitxm/rasp/releases/download/v@VERSION@/rasp-aarch64-unknown-linux-musl.tar.xz",
          verified: "github.com/pulkitxm/rasp/"
      sha256 "@SHA256_LINUX_AARCH64@"
    end
    on_intel do
      url "https://github.com/pulkitxm/rasp/releases/download/v@VERSION@/rasp-x86_64-unknown-linux-musl.tar.xz",
          verified: "github.com/pulkitxm/rasp/"
      sha256 "@SHA256_LINUX_X86_64@"
    end
  end

  def install
    bin.install "rasp"
  end

  test do
    assert_match version.to_s, shell_output("#{bin}/rasp --version")
  end
end
