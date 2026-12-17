{
  lib,
  stdenv,
  pkgs,
  crane,
  buildNpmPackage,
  importNpmLock,
  asciidoctor,
  installShellFiles,
  git,
  gitMinimal,
  libiconv,
  ps,
  version,
  gitHead ? null,
}: let
  rustToolchain = pkgs.rust-bin.fromRustupToolchainFile ../rust-toolchain;
  craneLib = (crane.mkLib pkgs).overrideToolchain rustToolchain;

  basicArgs = {
    pname = "radicle-explorer-rust";
    version = "0.0.0";
    src = lib.cleanSourceWith {
      src = ./..;
      filter = path: type: lib.hasSuffix ".adoc" path || craneLib.filterCargoSources path type;
      name = "source";
    };
    strictDeps = true;
  };

  cargoArtifacts = craneLib.buildDepsOnly basicArgs;

  crate = name: args:
    craneLib.buildPackage (basicArgs
      // {
        inherit (craneLib.crateNameFromCargoToml {cargoToml = ../crates/${name}/Cargo.toml;}) pname version;
        inherit cargoArtifacts;
        nativeBuildInputs = [git] ++ lib.optionals stdenv.hostPlatform.isDarwin [libiconv];
        cargoExtraArgs = "-p ${name}";
        doCheck = false;
      }
      // args);
in {
  inherit rustToolchain;

  radicle-httpd = crate "radicle-httpd" {
    nativeBuildInputs = [git asciidoctor installShellFiles] ++ lib.optionals stdenv.hostPlatform.isDarwin [libiconv];
    nativeCheckInputs = [ps];
    env =
      {
        RADICLE_HTTPD_VERSION = version;
      }
      // lib.optionalAttrs (gitHead != null) {
        GIT_HEAD = gitHead;
      };
    postInstall = ''
      for page in crates/radicle-httpd/radicle-httpd.1.adoc; do
        asciidoctor -d manpage -b manpage $page
        installManPage ''${page::-5}
      done
    '';
  };

  radicle-search = crate "radicle-search" {};

  radicle-explorer = buildNpmPackage {
    pname = "radicle-explorer";
    version = (lib.importJSON ../package.json).version;
    src = ../..;
    npmDeps = importNpmLock {npmRoot = ../..;};
    npmConfigHook = importNpmLock.npmConfigHook;
    npmWorkspace = "explorer";
    npmRebuildFlags = ["--ignore-scripts"];
    postPatch = ''
      patchShebangs --build explorer/scripts
    '';

    doCheck = false;
    nativeCheckInputs = [gitMinimal];
    checkPhase = ''
      runHook preCheck
      pushd explorer
      scripts/check
      npm run test:unit
      popd
      runHook postCheck
    '';

    installPhase = ''
      runHook preInstall
      mkdir -p "$out"
      cp -r -t "$out" explorer/build/*
      runHook postInstall
    '';
  };
}
