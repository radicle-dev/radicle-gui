# Radicle Desktop

This desktop application lets you interact with [Radicle][rad], a peer-to-peer
code collaboration and publishing stack.

It lives in the `desktop/` folder of the radicle-gui repository, next to the
Radicle web explorer. Install dependencies at the repository root, and run all
other commands below from `desktop/`.

## Installation

See [radicle.dev/desktop#install](https://radicle.dev/desktop#install).

### From source

**Prerequisites:**

- [Node.js][nod] (24 or higher) and [npm][npm]
- [Rust][rus] toolchain (1.77 or higher)
- [Tauri system dependencies][tau]

On Windows, NPM's script shell must be set to a POSIX compatible shell such as
[Git Bash][gfw]:

```
npm config set script-shell "C:\\Program Files\\git\\bin\\bash.exe"
```

Run the following commands to build the desktop app locally:

```
git clone https://seed.radicle.dev/z4V1sjrXqjvFdnCUbxPFqd5p4DtH5.git radicle-gui
cd radicle-gui
npm ci -w desktop
cd desktop
npm run tauri build
```

Then run one of the builds that the script outputs at the end.

### Windows x64 offline preview

On a macOS or Linux packaging host with NSIS, jq, curl and shasum, run:

```sh
scripts/package-windows path/to/windows-x64-release path/to/Radicle-x64.msi
```

The first argument is the directory containing the Windows release build of
`radicle-tauri.exe` and its matching `WebView2Loader.dll`. The second is the
Heartwood 1.10.3 Windows x64 MSI from the [upstream CI run][windows-msi].
The recipe checks the MSI and both vendor installers by SHA-256. For an
offline build, set `WINDOWS_PAYLOAD_DIR` to a directory containing the two
pinned vendor installers named `GitSetup.exe` and `WebView2Setup.exe`.

The unsigned preview appears in `releases/<version>/`. Setup provides the
Radicle CLI, node, Git helper, Git for Windows and the Evergreen WebView2
Runtime. Windows can request administrator approval. Search for **Radicle
Desktop Preview** in Start. Git and WebView2 remain available to other apps
after removing Desktop.

The Desktop build tested with this recipe used the synchronous artifact
client's [Windows socket change][windows-socket]. Until it is available in
the pinned client dependency, a Windows build needs that change separately.
To test the installed toolchain, run `.\tests\windows-peers.ps1` in a fresh
Windows PowerShell with Git and Radicle on PATH. It creates two disposable
identities, pushes a commit and patch, and checks the second peer's clone
over loopback.

[windows-msi]: https://github.com/radicle-dev/heartwood/actions/runs/34253400986
[windows-socket]: https://radicle.network/nodes/iris.radicle.network/rad:z4VYyJ9KuwMNkXGQnmKuGPGKw3inv/patches/1094c2ff677730fb19a5ef437ba3c1f97d4de235

## Development

To start the app in development mode with hot reload:

```
npm run dev
```

To log how long every backend command takes, for performance work, set
`VITE_LOG_INVOKE_TIMINGS=true`. Each call then prints
`[invoke] <command> <ms>ms` to the browser console (visible at debug level):

```
VITE_LOG_INVOKE_TIMINGS=true npm run dev
```

A dev build uses its own identifier, so it runs next to an installed release,
and it never registers itself as the handler for `rad:` links. On Linux and
Windows, open a link in it by starting the dev binary a second time with the
link as its argument, while `npm run dev` is running:

```
target/dev-without-assertions/radicle-desktop rad:z4V1sjrXqjvFdnCUbxPFqd5p4DtH5
```

On macOS links only reach app bundles. Quit the installed app, then build and
open a debug bundle:

```
npm run tauri build -- --debug --bundles app
```

## Releasing

The release tag is signed with your Radicle key. Set up Git to sign with it:

```
git config set gpg.format ssh
git config set user.signingKey "$(rad self --ssh-key)"
```

The `register` phase records each release file, its download URL and its
`sha256` in the release of the tag with radicle-artifact. Install it with:

```
curl -sSf https://files.radicle.dev/releases/radicle-artifact/install | sh
```

Releases are driven by an interactive, phased script. Start one with:

```
scripts/release --phase prep --version X.Y.Z
```

Each phase does its mechanical work, then prints the manual tasks for its gate
and the exact flag to resume with. List the phases and see the configuration
with `scripts/release --list` and `scripts/release --help`. Releases are tagged
`releases/desktop/<version>`.

## Getting in touch

To get in touch with the maintainers, sign up to our [official chat on
Zulip][zul].

## License

The UI is distributed under the terms of GPLv3. See [LICENSE][lic] for details.

[gfw]: https://gitforwindows.org
[lic]: ./LICENSE
[rad]: https://radicle.dev
[nod]: https://nodejs.org
[npm]: https://www.npmjs.com
[rus]: https://www.rust-lang.org/
[tau]: https://v2.tauri.app/start/prerequisites/#system-dependencies
[zul]: https://radicle.zulipchat.com/#narrow/stream/444463-desktop
