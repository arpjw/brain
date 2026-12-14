class Brain < Formula
  desc "Local-first, Rust-native cross-agent persistent memory runtime"
  homepage "https://github.com/arpjw/brain"
  version "0.1.0"
  license "Apache-2.0"

  on_macos do
    on_arm do
      url "https://github.com/arpjw/brain/releases/download/v#{version}/brain-aarch64-apple-darwin.tar.gz"
    end
  end

  on_linux do
    on_intel do
      url "https://github.com/arpjw/brain/releases/download/v#{version}/brain-x86_64-unknown-linux-gnu.tar.gz"
    end
  end

  def install
    bin.install "brain"
    generate_completions_from_executable(bin/"brain", "completions")
  end

  test do
    assert_match "brain", shell_output("#{bin}/brain --version")
  end
end
