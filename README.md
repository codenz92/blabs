<img src=".github/header.png" alt="A hood made of blabs' own source code, with nobody in it. Next to it: $ blabs yourprogram, this file knows who you are.">

# blabs

Programs remember who built them. `blabs` shows you what yours gives away: your username, your home folder, your real name, even keys you left in.

You don't have to put any of that there yourself. Compilers write the paths of source files into what they build, and those files are usually in your home folder. I checked 53 Mac apps, and 17 had a home folder left inside by whoever built them, or part of them.

## See it work

This is `blabs`, built the normal way, then run on itself:

```
$ cargo build --release
$ blabs target/release/blabs
home folders   9 places
username       none
real name      none
computer name  not checked, too short or common to mean anything
your email     not checked, yours is already private
keys           none
other emails   none
result         this file knows who you are
```

And built again with [one setting](#fix-what-it-finds):

```
$ RUSTFLAGS="--remap-path-prefix $HOME=~" cargo build --release
$ blabs target/release/blabs | tail -1
result         nothing found
```

`--list` shows where each one is. Private things are starred out, so you can share the output:

```
home folders   9 places
  0x000720f3  /Users/*****/.rustup/toolchains/stable-aarch64-apple-darwin/lib/rustlib/src/rust/library/core/src/str/pattern.rs
```

## What it finds

- **Paths:** anything in a home folder, yours or somebody else's.
- **Names:** your username, real name and computer name.
- **Email:** the one git uses. Other people's are listed but don't count, because most come from libraries.
- **Keys:** AWS, GitHub, GitLab, Slack, Stripe, Google, OpenAI, Anthropic, npm, and private keys.
- **Anything else:** whatever you ask for, with `--also "project name"`.

It works out who you are from your computer, and sends nothing anywhere. (On a work PC, Windows itself may ask your company's server for your name.)

You could look for your name with `strings` and `grep`, but `blabs` also looks:

- inside `.zip`, `.tar` and `.gz`, and ones inside each other, whatever they're called: `.jar`, `.apk`, `.ipa`, `.tgz`
- at the two-byte text Windows programs use
- at file names, where links lead, and the username a tar keeps of whoever packed it
- through whole folders at once. A Mac app is a folder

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

## Fix what it finds

Stripping a program doesn't remove the paths. Tell the compiler to swap your home folder for a `~` instead.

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

Then run `blabs` again.

A key has to come out of the source code. If the program was ever shared, replace the key too.

## Check every build

It exits with 0 if nothing was found, 1 if something was, and 2 if it couldn't check everything, so it can stop a release. On GitHub Actions, on Linux:

```yaml
- name: Check it doesn't give me away
  env:
    ME: ${{ secrets.MY_USERNAME }}
  run: |
    curl -sL https://github.com/codenz92/blabs/releases/latest/download/blabs-linux-x86_64.tar.gz | tar xz blabs
    ./blabs --list --user "$ME" target/release/myapp
```

Build servers have a different username, which is why it needs yours. Keep it in a secret, or the workflow gives you away instead.

## Options

```
--list         show every place, not only the counts
--show         don't hide private things
--also <text>  look for this too, can be used more than once
--user <name>  look for this username instead of yours
```

File names you type are printed as they are, even with your name in them.

## What it can't see

- Anything encrypted, or packed some other way, including `.xz`, `.7z`, `.dmg` and most installers. It tells you when it finds one of the common kinds, so you can unpack it first.
- Passwords, and keys with no recognisable start.
- Your name in another form, like a nickname. Use `--also` for those.
- Usernames and computer names like `admin` or `Mac`. They're too common to mean anything, so it skips them and says so.

"Nothing found" doesn't mean the file is anonymous.

## How it's made

Rust, with no dependencies. It opens zips, tars and gzips with its own code, and stops at a limit, so one made to fill your memory can't. A 360 MB program takes about three seconds on an M2 Max. Every push is tested on macOS, Linux and Windows.

The hood is made of [its source](src/lib.rs).

## License

MIT
