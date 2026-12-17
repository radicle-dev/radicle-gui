{
  lib,
  stdenv,
  rust-bin,
  makeRustPlatform,
  cargo-tauri,
  importNpmLock,
  fetchFromGitHub,
  nodejs,
  pkg-config,
  wrapGAppsHook4,
  glib,
  gtk3,
  libsoup_3,
  openssl,
  webkitgtk_4_1,
  git,
  openssh,
  playwright-driver,
  radicle-node,
  writableTmpDirAsHomeHook,
  gitHead ? null,
}:
let
  rTc = rust-bin.fromRustupToolchainFile ../rust-toolchain.toml;
  rustPlatform = makeRustPlatform {
    cargo = rTc;
    rustc = rTc;
  };
in
rustPlatform.buildRustPackage (finalAttrs: {
  pname = "radicle-desktop";
  version = (lib.importJSON ../crates/radicle-tauri/tauri.conf.json).version;

  src = ../..;
  cargoRoot = "desktop";
  buildAndTestSubdir = "desktop";

  cargoDeps = rustPlatform.importCargoLock {
    lockFile = ../Cargo.lock;
    outputHashes = {
      "radicle-job-0.6.0" = "sha256-tOJCu/XbVA6wJYIKw8KWJl927Mbn6A9b8cEsQt1g120=";
    };
  };

  npmDeps = importNpmLock { npmRoot = ../..; };
  npmRebuildFlags = [ "--ignore-scripts" ];

  twemojiAssets = fetchFromGitHub {
    owner = "twitter";
    repo = "twemoji";
    tag = "v14.0.2";
    hash = "sha256-YoOnZ5uVukzi/6bLi22Y8U5TpplPzB7ji42l+/ys5xI=";
  };

  postPatch = ''
    patchShebangs desktop/scripts/{copy-katex-assets,check-js,check-rs}

    mkdir -p desktop/public/twemoji
    cp -t desktop/public/twemoji -r -- ${finalAttrs.twemojiAssets}/assets/svg/*
    : >desktop/scripts/install-twemoji-assets
  '';

  env = {
    HW_RELEASE = "nixpkgs";
    PLAYWRIGHT_BROWSERS_PATH = playwright-driver.browsers;
    PLAYWRIGHT_SKIP_BROWSER_DOWNLOAD = true;
    PLAYWRIGHT_SKIP_VALIDATE_HOST_REQUIREMENTS = true;
    RUST_SRC_PATH = "${rTc}/lib/rustlib/src/rust/library";
  }
  // lib.optionalAttrs (gitHead != null) {
    GIT_HEAD = gitHead;
  };

  nativeBuildInputs = [
    cargo-tauri.hook
    importNpmLock.npmConfigHook
    nodejs
    pkg-config
    wrapGAppsHook4
  ];

  buildInputs = [
    glib
    gtk3
    libsoup_3
    openssl
  ]
  ++ lib.optionals stdenv.hostPlatform.isLinux [ webkitgtk_4_1 ];

  propagatedBuildInputs = [ radicle-node ];

  doCheck = false;
  nativeCheckInputs = [
    git
    openssh
    radicle-node
    writableTmpDirAsHomeHook
  ];

  checkPhase = ''
    runHook preCheck

    pushd desktop
    export RAD_PASSPHRASE=""
    rad auth --alias test
    bins="tests/tmp/bin/heartwood/$HW_RELEASE"
    mkdir -p "$bins"
    cp -t "$bins" -- ${radicle-node}/bin/*
    echo -n "$HW_RELEASE" >tests/support/heartwood-release

    npm run build:http
    npm run test:unit
    scripts/check-js
    scripts/check-rs
    popd

    runHook postCheck
  '';

  __darwinAllowLocalNetworking = true;

  passthru = {
    inherit (finalAttrs) env;
  };

  meta = {
    description = "Radicle desktop app";
    license = lib.licenses.gpl3Only;
    platforms = lib.platforms.unix;
    mainProgram = "radicle-desktop";
  };
})
