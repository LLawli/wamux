// The install and toolchain blocks of the Get started guide (#289), per
// platform. Plain data: the commands come from README.md, docs/TERMUX.md and
// docs/DEPLOYMENT.md, and the daemon version is resolved when they run.
"use strict";

const WamuxGuideInstall = (() => {
  const RELEASES = "https://github.com/LLawli/wamux/releases/download";
  // The latest release tag without its "v", so no command carries a placeholder.
  const LATEST = "V=$(curl -s https://api.github.com/repos/LLawli/wamux/releases/latest | sed -n 's/.*\"tag_name\": *\"v\\([^\"]*\\)\".*/\\1/p')";
  // The protos of the installed release, so the stubs match the daemon.
  const CLONE_RELEASE = [LATEST, `git clone --depth 1 --branch "v\${V}" https://github.com/LLawli/wamux`];
  const PLIST = "io.github.llawli.wamux.plist";

  const INSTALL = {
    linux: {
      text: "The package starts nothing by itself: the last line runs the daemon as a systemd user service. It needs no configuration: the SQLite store and the socket live in ~/.local/state/wamux. On a headless or SSH-only machine run sudo loginctl enable-linger \"$USER\" once, so the user service has a session.",
      blocks: [
        { caption: "Debian and Ubuntu (amd64)", code: ["sudo apt install curl", LATEST, `curl -fLO ${RELEASES}/v\${V}/wamux_\${V}_amd64.deb`,
          "sudo apt install ./wamux_${V}_amd64.deb", "systemctl --user enable --now wamux"] },
        { caption: "Any other x86_64 Linux (static tarball)", code: ["sudo apt install curl", LATEST,
          `curl -fLO ${RELEASES}/v\${V}/wamux-\${V}-x86_64-unknown-linux-musl.tar.gz`,
          "tar -xzf wamux-${V}-x86_64-unknown-linux-musl.tar.gz", "cd wamux-${V}-x86_64-unknown-linux-musl",
          "mkdir -p ~/.local/bin ~/.config/systemd/user", "cp wamux ~/.local/bin/",
          "cp contrib/wamux.service ~/.config/systemd/user/", "systemctl --user daemon-reload",
          "systemctl --user enable --now wamux"] },
      ],
    },
    macos: {
      text: "The PKG is not signed by Apple: curl leaves no quarantine flag, but one downloaded in a browser needs Open Anyway in System Settings, Privacy & Security. The LaunchAgent runs it at login, with the socket in ~/Library/Application Support/wamux.",
      blocks: [
        { caption: "The PKG (Apple silicon and Intel)", code: [LATEST, `curl -fLO ${RELEASES}/v\${V}/wamux-\${V}-macos-universal.pkg`,
          "sudo installer -pkg wamux-${V}-macos-universal.pkg -target /"] },
        { caption: "Run it at login", code: ['mkdir -p -m 700 "$HOME/Library/Application Support/wamux"',
          'mkdir -p "$HOME/Library/Caches/wamux" "$HOME/Library/LaunchAgents"',
          `sed "s|/Users/YOU|$HOME|g" /usr/local/share/wamux/contrib/${PLIST} \\`,
          `  > "$HOME/Library/LaunchAgents/${PLIST}"`,
          `launchctl bootstrap "gui/$(id -u)" "$HOME/Library/LaunchAgents/${PLIST}"`] },
      ],
    },
    docker: {
      text: "Compose brings up the daemon and Postgres from a checkout. The socket is run/wamux.sock inside it, 0660, so whoever opens it must share your uid or gid.",
      blocks: [
        { caption: "From a checkout", code: [...CLONE_RELEASE.slice(0, 1), `git clone --depth 1 --branch "v\${V}" https://github.com/LLawli/wamux "$HOME/wamux"`, 'cd "$HOME/wamux"',
          "mkdir -p run    # yours: if Docker creates it, root owns it", "WAMUX_UID=$(id -u) WAMUX_GID=$(id -g) docker compose up -d --build"] },
      ],
    },
    termux: {
      text: "Run these inside Termux, not an adb shell. The socket is /data/data/com.termux/files/usr/var/run/wamux.sock and needs no configuration.",
      blocks: [
        { caption: "The package", code: [LATEST, `curl -fLO ${RELEASES}/v\${V}/wamux_\${V}_aarch64.deb`, "apt install ./wamux_${V}_aarch64.deb"] },
        { caption: "Keep it running", code: ["pkg install termux-services    # then restart Termux once", "sv-enable wamux"] },
      ],
    },
  };

  // ---- toolchain for the stubs step ------------------------------------------

  const PACKAGES = {
    apt: {
      grpcurl: ["# grpcurl: https://github.com/fullstorydev/grpcurl/releases (or brew install grpcurl)", "sudo apt install curl git jq qrencode"],
      python: ["sudo apt install curl git python3 python3-venv"],
      go: ["# Go 1.26 or newer: https://go.dev/dl", "sudo apt install curl git protobuf-compiler"],
      js: ["sudo apt install curl git nodejs npm"],
      rust: ["# Rust: https://rustup.rs", "sudo apt install curl git protobuf-compiler build-essential"],
    },
    brew: {
      grpcurl: ["brew install grpcurl jq qrencode"], python: ["brew install python"], go: ["brew install go protobuf"],
      js: ["brew install node"], rust: ["brew install rust protobuf"],
    },
    pkg: {
      grpcurl: ["pkg install grpcurl jq libqrencode"],
      python: ["pkg install git python python-grpcio protobuf libgrpc"],
      go: ["pkg install git golang protobuf"], js: ["pkg install git nodejs"], rust: ["pkg install git rust protobuf"],
    },
  };
  const MANAGER = { linux: "apt", docker: "apt", macos: "brew", termux: "pkg" };

  // Termux has no grpcio-tools and no venv with the system grpcio: it uses the
  // packaged grpcio, a pure-Python protobuf and protoc with the grpc plugin.
  const TERMUX_PYTHON_STUBS = ["git clone https://github.com/LLawli/wamux", "pip install protobuf",
    "protoc -I {proto} --python_out=. --grpc_out=. --plugin=protoc-gen-grpc=$PREFIX/bin/grpc_python_plugin {proto}/*.proto"];

  const PROJECT = {
    grpcurl: [], go: ["mkdir myapp && cd myapp"], js: ["mkdir myapp && cd myapp", "npm init -y"],
    rust: ["cargo new myapp && cd myapp"], python: ["mkdir myapp && cd myapp", "python3 -m venv .venv && . .venv/bin/activate"],
  };

  const LIBRARIES = {
    python: ["pip install qrcode"], go: ["go get github.com/mdp/qrterminal/v3"], js: ["npm install qrcode-terminal"],
    rust: ["cargo add qrcode@0.14"],
  };

  function projectLines(platform, lang) {
    const project = PROJECT[lang];
    return platform === "termux" ? project.filter((l) => !l.includes("venv")) : project;
  }

  /** The packages and the project directory for one platform and language. */
  function toolchainOf(platform, lang) {
    // `go install` puts protoc-gen-go and protoc-gen-go-grpc in ~/go/bin.
    const goPath = lang === "go" ? ['export PATH="$HOME/go/bin:$PATH"'] : [];
    return [...PACKAGES[MANAGER[platform]][lang], ...goPath, ...projectLines(platform, lang)];
  }

  /** Swaps the plain clone line of a stubs block for the clone of the installed release. */
  function releaseClone(code) {
    return code.replace("git clone https://github.com/LLawli/wamux", CLONE_RELEASE.join("\n"));
  }

  function termuxPythonStubs(protoDir) {
    return TERMUX_PYTHON_STUBS.map((l) => l.replaceAll("{proto}", protoDir)).join("\n");
  }

  return { LATEST, releaseClone, INSTALL, toolchainOf, librariesOf: (lang) => LIBRARIES[lang] || [], termuxPythonStubs };
})();

if (typeof module !== "undefined") module.exports = WamuxGuideInstall;
