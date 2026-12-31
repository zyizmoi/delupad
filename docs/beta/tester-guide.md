# Delupad beta: tester guide

Thank you for testing Delupad. The beta runs on **macOS and Linux**. Android is experimental: it has an [`.apk` to install](#android-experimental). The Mac and Linux files are tester builds from outside the app stores (ad-hoc signed on Mac, not notarized), so your computer may ask you to confirm the first launch. That is expected.

Your build stamp looks like `0.4.0+20261230T0600Z`: the version, then the build time. Every version before 1.0.0 is a beta. It is in **Settings → About**. Include it in every bug report.

## Before you start

- Test with a **copy** of a notes folder, or a fresh folder. Keep your original backed up until you trust the build.
- A new install suggests a `Documents/Delupad/notes` folder. On a Mac, **Continue** opens a folder panel on your Documents: press **Use This Folder** once to let Delupad in. The first screen also lets you **Choose another place…** or **Use a folder I already have…**. If an earlier beta already keeps your notes, they stay where they are, shown as **Inside Delupad** (in Finder: `~/Library/Containers/app.delu.pad/Data/Documents/Delupad/notes`).
- On a Mac or on Linux, use the one-line installer below. For Android, see [Android](#android-experimental).

## Install on macOS or Linux (one line, recommended)

Quit Delupad if it is open, then run this in Terminal:

```sh
curl -fsSL https://delupad.app/install.sh | sh
```

It downloads the current beta for your computer's chip from the latest GitHub release, checks the download against that release's `SHA256SUMS` file, refuses to run while Delupad is open, and installs it. It stops and installs nothing if any check fails. A curl download carries no quarantine flag, so macOS does not block the first launch. The build is still ad-hoc signed and not notarized.

To install a particular release instead of the latest, set `DELU_BETA_TAG` to its tag (for example `v0.4.0`) just before `sh`.

**On macOS** the app goes into your Applications folder.

**On Linux** it works on x86_64 and aarch64, for you only, with no sudo. It puts the app in `~/.local/delupad.app`, the commands `delu-pad` and `delu` in `~/.local/bin` (add that folder to your PATH if the installer says it is missing), and a **Delupad** menu entry with its icons under `~/.local/share`. It also stops if your system lacks a library Delupad needs, and names it. Delupad needs a Vulkan graphics driver (on Debian or Ubuntu: `mesa-vulkan-drivers` and `libvulkan1`). The build targets glibc 2.35 and newer (Ubuntu 22.04 and later).

### A keyring on Linux (recommended, not required)

Delupad saves your API keys and sign-ins in your system keyring: GNOME Keyring, KWallet, or another app that offers the Secret Service. GNOME and KDE desktops usually have one already. If yours does not:

- **GNOME Keyring:** `sudo apt install gnome-keyring` (Debian, Ubuntu), `sudo dnf install gnome-keyring` (Fedora) or `sudo pacman -S gnome-keyring` (Arch), then log out and in again.
- **KWallet:** on KDE, turn on **Use KWallet for the Secret Service interface** in **System Settings → KDE Wallet**.

Without a keyring Delupad works as usual, but keeps keys and sign-ins only until you quit, and says so where you enter one. It never writes a key to a file. Sync keeps its key the same way, so without a keyring you join or restore again after every restart. A key you pasted before the keyring started is also kept only until you quit: after a restart, add it again. And if Delupad once runs without your keyring, it forgets which keys were saved there: add them again.

## Updating

There is no in-app updater, so updating means installing the new build over the old one. Quit Delupad first.

- **Mac and Linux:** run the one-line installer again.
- **Android:** download the new `.apk` and install it over the old one (see [Android](#android-experimental)). If Android refuses, [open an issue](https://github.com/zyizmoi/delupad/issues) and wait for an answer **before** you uninstall anything, because uninstalling deletes the notes kept inside the app.

On a Mac, an update makes macOS ask for your password before Delupad can use a key it saved. With sync on, Delupad first says so: press **Continue**, enter your password and press **Always Allow**, and macOS asks once per update. With **Allow** it asks again at each start, twice. If you close the message, sync waits until you press **Try now** in **Settings → Sync**. A saved AI key is asked for when Delupad first uses it.

Then check the stamp in **Settings → About**.

## Install on macOS by hand (disk image)

Download the `.dmg` for your Mac from the GitHub releases page: `macos-arm64` for Apple silicon, `macos-x86_64` for Intel. macOS asks twice, once for the disk image and once for the app.

1. Double-click the `.dmg`. macOS says it was not opened. Choose **Done**, not **Move to Trash**.
2. Open **System Settings → Privacy & Security** and scroll to the line about the `.dmg`. Choose **Open Anyway**, then **Open Anyway** again, enter your administrator name and password and choose **OK**.
3. Drag **Delupad** into **Applications**. If an older one is there, choose **Replace**.
4. Double-click Delupad in Applications. macOS says it was not opened. Choose **Done** again.
5. Back in **Privacy & Security**, choose **Open Anyway** for Delupad, enter the password and choose **OK**. Delupad starts, and from then on it opens normally.

On macOS 15 and later, right-click → Open no longer gets past this. Apple's guide: [open an app that can't be installed or verified](https://support.apple.com/guide/mac-help/open-apps-that-cant-be-installed-or-verified-mh40246/mac).

## Install on Linux by hand (AppImage)

Download the AppImage from the GitHub releases page, then:

```sh
chmod +x delu-pad-*.AppImage
./delu-pad-*.AppImage
```

If it cannot mount (no FUSE), extract it and run the extracted app:

```sh
./delu-pad-*.AppImage --appimage-extract
./squashfs-root/AppRun
```

## Android (experimental)

The [GitHub releases page](https://github.com/zyizmoi/delupad/releases) has an `.apk` for a device with Android 8 or newer and a 64-bit ARM processor. Its name ends in `-arm64-release.apk`. Read the known problems at the top of [the Android page](../development/android.md) first.

1. To check the download, compare its SHA-256 with the line for it in the release's `SHA256SUMS`: `shasum -a 256 <file>` on a Mac, `sha256sum <file>` on Linux.
2. Open the file on the device. Android asks you to allow installs from the app you opened it with, such as your browser or file manager. Allow it, then choose **Install**. You can turn the permission off again afterwards.

**Over an app you already have.** The beta 5 download and this one are signed with the same key, so this one installs over it and keeps your notes. An app you built from source is signed with your own key: the download cannot install over it. Export your notes before you uninstall it.

**If you used the beta 5 app,** replace any AI key you typed in it, with your provider. That app wrote what you typed to the phone's system log.

On a new install the first page asks where your notes live. In `Documents/Delupad/notes`, or a folder you pick, they stay on the phone when you remove Delupad. If you chose **Keep notes inside Delupad**, or you installed an earlier version, they are kept inside the app, so **uninstalling Delupad deletes them**. To work with a folder that stays on the device, use **Add folder**.

## Delu Sync (Beta)

Delu Sync keeps your notes the same on your devices. They are encrypted on your device first. It is off until you turn it on, and it is in beta: **keep a backup of your notes** while you try it.

It has been tried on a Mac, on a Pixel and on Linux (Linux with a server of our own, not with Cloudflare).

**What it costs:** nothing on Cloudflare's free plan, and no card is needed. You can also [run your own server](../sync-server.md#your-own-server).

**Try it** with a copy of a notes folder:

1. On a Mac or Linux computer, open **Settings → Sync** and press **Connect**.
2. Press **Continue to Cloudflare**. In the browser, choose your account and allow it.
3. Save your recovery key, then press **Turn on sync**. Lose every device and the key, and the synced copy can't be opened again.
4. Press **Add…** and follow the steps to add your phone or another computer. An Android phone joins by invite: press **Join…** on the phone.

The [sync server guide](../sync-server.md) says more.

**Known:**

- An edit goes out two minutes after you stop writing, or when you leave the app. The other device takes it in when you come back to it. **Sync now** does both at once.
- On Linux, an edit still unsent when you quit goes out at the next start.
- The server keeps old versions of your notes, so it fills up over months. When it is full, your notes stay on your devices and Delupad offers a new copy.
- After you move to a new server or a new copy, a note changed on two devices can come twice in one note. Both texts are there; delete the one you do not want.

**Please report:** any text that is lost, changed or doubled, anything that stays "Syncing…" or "Not syncing", and any step you could not follow. Say which devices you used. Never send your recovery key, setup password or an invite.

## What this beta does not do

- **No sync with a git host.** **Settings → Sync** shows "Send to a git host" greyed out with a "Coming soon" tag.
- **No voice notes.** Your system's own dictation still types into a note.
- **Delu does nothing until you connect an AI.** The beta carries no API keys. In **Settings → Delu AI**, add your own key, sign in, or choose a model on your computer (below). Delupad asks once before anything is sent. After that, what goes to your service is: the paragraphs Delu reads, with the note's title; up to five short passages from earlier notes when it looks for contradictions; your reply and Delu's comment when you **Argue back**; and passages from pairs of notes when Delu suggests how they are linked. That is the only way Delupad sends note text anywhere.
- **A model on your own computer (Mac and Linux).** Start Ollama, LM Studio, llama.cpp or a similar app with a model downloaded, then in **Settings → Delu AI** choose **On this computer**. No key is needed, and what Delu reads goes to that app, not to a service. Models that Ollama runs online are not offered. An app can still pass text on by itself (LM Studio with LM Link on uses your other devices): that is set in the app. A model on your computer asks questions; it doesn't look for tensions between notes yet.
- **No telemetry and no update check.** GitHub serves the release files and keeps its own download counts. The install address serves the installer and may count those requests (country, curl or browser, no IP address). The app sends nothing about you. Other downloads happen only when you ask: the search model (about 30 MB, once, from huggingface.co, then used on your device) and web images in notes (off by default). **Settings → General → Network and privacy** lists each path, and [network.md](../architecture/network.md) has the full table.
- There is no Windows, iOS or web version of the beta.

## What to try

Short notes are welcome: try a small folder of a few short paragraphs as well as a long one. Keys are written for Mac; on Linux use Ctrl instead of ⌘.

- **Writing.** Write, quit, reopen: your words are plain Markdown files. Paste or cut, then Undo: only the paste or cut should come back. Keep a note open, change the same file in another editor, then come back. To see the first-run tour again, use **Settings → General → Getting started → Open**, or the command panel's **Open the tutorial**.
- **Comments and replies** (most need an AI service). Add your own comment with ⌘⇧K and highlight with ⌘⇧Y; both work without AI. Delete a comment and choose **Undo** within 8 seconds. Press **Check me** (⌘↵), then try **Fair point**, **Dismiss** and **Argue back**. Type half a reply, open another note, come back: your words should still be there. Send a reply and press **Stop** before the answer arrives. Rename or move a note that has comments: they go with it.
- **Held keys.** Hold the arrow keys, Backspace and Return in a note, in a comment and on a button. Open a second window with ⌘⇧N and try again. A held key should never change a note you were not typing in.
- **Graph and Connections.** Open **Links** in the top bar and try the filters. Open the Graph and switch between **Links** and **Table**. In **Settings → Connections and graph**, download the search model, look at what Delu suggests, then **Confirm** or **Not related**. Turn **Suggest how notes relate** off and check that suggestions stop.
- **API keys.** A pasted key shows as dots. Once saved you should see only a short hint, with **Replace key** and **Remove**, and no way to read the whole key again. If you find one, tell us.
- **Android.** Hold a word to select it and drag the handles to the top or bottom edge: the page should scroll. Drag selected words somewhere else. Tap **Copy all** on the selection bar and paste into another app. Type several paragraphs quickly: nothing should repeat or go missing.

## Uninstalling and removing your data

On a computer, deleting the app does not delete the data it made. **Settings → About → Remove Delupad's data…** lists what goes (settings, saved sign-ins and keys, the downloaded search model), the note folders that stay, and any unsaved text in the recovery folder. It also offers an unchecked option to remove the `.delu` folders beside your notes, which holds Delu's comments, the Graph data, history and the library index. **Remove** deletes the data, then quits. Your notes are never deleted.

By hand:

1. Delete the app. On Mac, **Delupad** in Applications. On Linux, the folder `~/.local/delupad.app`, the links `delu-pad` and `delu` in `~/.local/bin`, `~/.local/share/applications/app.delu.pad.desktop` and the `app.delu.pad.png` files under `~/.local/share/icons/hicolor`, or the AppImage. On Android, uninstall in the device settings; that removes **your notes kept inside the app**, but not folders you added.
2. Delete the data folder. Mac: `~/Library/Containers/app.delu.pad` (older builds used `~/Library/Application Support/delu-pad`), plus `~/Library/Caches/delu-pad`. Linux: `~/.local/share/delu-pad` and `~/.cache/delu-pad`.
3. Delete the saved sign-ins and keys from your keychain. Delupad keeps them under two service names: `Delupad AI keys` (provider keys and the ChatGPT sign-in) and `Delupad sync and git` (the sync token, git tokens and SSH keys). Builds before beta.3 may still have them under `pad.delu.reader` and `app.delu.pad`, so delete those too. On a Mac use Keychain Access; on Linux use your keyring app (for example Seahorse). Search each name and delete every matching item, and leave other apps' entries alone.

Your notes folder and the `.delu` folders beside it are yours. If you delete them too, Delu's comments, the Graph data and the Trash in them go with them.

## Reporting a bug

Send your report to the person who sent you this build. Include:

- the **build stamp** from Settings → About;
- your computer (Apple silicon or Intel Mac, Linux `arm64` or `x86_64`, or your Android device) and its OS version;
- the steps you took, what happened and what you expected instead;
- a screenshot for anything visual;
- whether the app quit completely or only part of it misbehaved.

Attach a note file only if you are comfortable sharing it, and redact anything personal first. Beta builds carry no API keys, so there is nothing to leak from the app, but your note text is yours.
