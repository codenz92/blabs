# blabs

Finds what a program gives away about you before you ship it.

```
$ blabs --list target/release/myapp
home folders   1 place
  0x00042f6c  /Users/*****/.cargo/registry/src/some-crate/lib.rs
username       none
real name      none
computer name  1 place
  0x00051a20  built on *****
your email     none
keys           1 place
  0x00051b08  token=ghp_*****
other emails   none
result         this file knows who you are, and has a key in it
```

It looks for:

- home folder paths, which contain your username
- your username, real name, computer name and git email
- API keys and private keys: AWS, GitHub, GitLab, Slack, Stripe, Google, OpenAI, Anthropic, npm, PEM
- anything else you ask for, with `--also "project name"`

Give it a program, or a folder to check everything in it. A Mac app is a folder. It opens `.zip`, `.tar` and `.gz`, and ones inside each other, whatever they're called: `.jar`, `.apk`, `.ipa`, `.tgz`. File names are checked too, and so is the username a tar keeps of whoever packed it.

It works out who you are from your computer, and sends nothing anywhere. (On a work PC, Windows itself may ask your company's server for your name.) Private things are starred out, so you can share the output. Use `--show` to see them. File names you type are printed as they are.

## Install

macOS:

```
curl -L https://github.com/codenz92/blabs/releases/latest/download/blabs-macos.tar.gz | tar xz blabs
```

Linux, with `arm64` in place of `x86_64` if that's what you have:

```
curl -L https://github.com/codenz92/blabs/releases/latest/download/blabs-linux-x86_64.tar.gz | tar xz blabs
```

Windows, in PowerShell:

```
curl.exe -LO https://github.com/codenz92/blabs/releases/latest/download/blabs-windows.zip
tar -xf blabs-windows.zip blabs.exe
```

That puts `blabs` in the folder you're in. Run it with `./blabs`, or move it somewhere in your `PATH`.

The same files are on the [releases page](https://github.com/codenz92/blabs/releases/latest), but macOS and Windows may warn you about ones you download in a browser, because they aren't signed by a registered developer. GitHub builds them from this code, and `gh attestation verify blabs-macos.tar.gz --repo codenz92/blabs` checks that.

Or build it yourself, with Rust:

```
cargo install --git https://github.com/codenz92/blabs
```

It has no dependencies. Every push is tested on macOS, Linux and Windows.

## Fix what it finds

Compilers write source paths into programs, for things like crash messages. Stripping the program doesn't remove those.

Rust:

```
RUSTFLAGS="--remap-path-prefix $HOME=~" cargo build --release
```

Rust, in PowerShell:

```
$env:RUSTFLAGS = "--remap-path-prefix $HOME=~"; cargo build --release
```

C, with clang or gcc:

```
cc -ffile-prefix-map=$HOME=~ ...
```

Then run `blabs` again. The first time it was run on its own release build, it found four paths.

A key has to come out of the source code. If the program was ever shared, replace the key too.

## Use it in a script

It exits with 0 if nothing was found, 1 if something was, and 2 if it couldn't check everything. Build servers have a different username, so pass yours with `--user` and the rest with `--also`.

Other people's emails are listed but don't count, because most come from libraries.

## What it can't see

- Anything encrypted, or packed some other way, including `.xz`, `.7z`, `.dmg` and most installers. It tells you when it finds one of the common kinds, so you can unpack it first.
- Passwords, and keys with no recognisable start.
- Your name in another form, like a nickname. Use `--also` for those.
- Usernames and computer names like `admin` or `Mac`. They're too common to mean anything, so it skips them and says so.

"Nothing found" doesn't mean the file is anonymous.

## License

MIT
