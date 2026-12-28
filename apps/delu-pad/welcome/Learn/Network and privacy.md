# Network and privacy

Delupad has no account, no telemetry and no server of its own. Your notes are plain Markdown files in a folder you own. This page lists every way something can leave your device, what it sends, and the switch that turns it on. If a path is not on this page, the app does not make it.

## The short version

- Nothing leaves the device until you turn it on.
- Delu sends part of your draft to the model provider you pick. A sheet names the provider and the host before the first read, and nothing is sent until you choose.
- Sync sends this folder to the git host you name, including `.delu/`.
- A share link sends one note, locked, to your own server, and keeps sending your edits to it until you stop the link.
- Earlier-note search downloads its model once from huggingface.co, then runs on the device.
- Web images are off by default.
- The beta download site counts each download by file, version, country and whether it came from curl or a browser. It keeps no IP address. The app itself sends nothing.
- No voice capture in this build: Delupad records no audio. System-keyboard dictation still types into the editor.
- Your key lives in the OS keychain, never in your notes folder. On the web it is kept in the tab's memory.

## Delu

Delu reads the paragraphs you are working on and leaves notes beside your text. When it reads, it sends:

- the paragraphs it reads, with short identifiers for the paragraphs so its notes can point at the right one;
- when it looks for contradictions, up to five short passages (800 characters each) from earlier notes it matches.

It does not send your own notes or your highlights. Your key goes only to the provider's host; it never goes with the text to a second company.

| You pick | Goes to | Then |
|---|---|---|
| Anthropic | api.anthropic.com | nothing further |
| OpenAI | api.openai.com | nothing further |
| Google | generativelanguage.googleapis.com | nothing further |
| OpenRouter | openrouter.ai | the maker of the model you pick |
| Vercel AI Gateway | ai-gateway.vercel.sh | the maker of the model you pick |
| OpenCode Go | opencode.ai | its model provider |
| ChatGPT subscription | api.openai.com | sign-in uses auth.openai.com |
| Ollama, LM Studio, llama.cpp and others | 127.0.0.1 on this machine | nothing further from Delupad |

A model on your own computer (Mac and Linux) needs no key. Delupad looks for one only after you choose **On this computer**. It never sends to a model that Ollama runs online. An app can still pass text on by itself: LM Studio with LM Link on runs a model on another of your devices. That is set in the app.

What happens to the text at Google and OpenRouter depends on the plan and the model:

- **Google, free tier:** Google may use what you send to improve its products, and people may read it. With billing on, it does not. In the EEA, the UK and Switzerland, Google requires billing on ([Google's terms](https://ai.google.dev/gemini-api/terms)).
- **OpenRouter:** OpenRouter passes your text to the maker of the model. It does not keep it unless you turn logging on in your OpenRouter account. Makers of free models may keep your text or train on it.

With no provider connected, Delu makes no network call and makes no reads.

Before the first read, a sheet names the provider and the host and asks when Delu should read. Until you choose, automatic reads wait and **Check me** opens the sheet. The same hold covers relation checks.

To stop it: Settings › Delu AI, choose **Only when I ask**, or pick a local model. To remove a key, use **Remove** beside the key field.

## Earlier-note search

Earlier-note search finds passages in earlier notes that may contradict the draft. The model (potion-base-8M, about 30 MB, MIT) is downloaded once from huggingface.co, through Hugging Face's CDN (`us.aws.cdn.hf.co`), then runs on this device. No note text is sent to download it. Once it is on, the search runs here; when Delu then looks for contradictions, up to five matched passages go with the draft to the provider above.

## Sync

Sync is off by default. When you turn it on and name a remote, this folder is sent to that git host after two idle minutes and when you quit. The folder includes `.delu/`: Delu's notes and the relation log. The host receives all of it. The access token lives in your system keychain and is sent only to that host, over HTTPS. The web build has no sync in v1.

## Share links

A share link lets anyone who has it read one note. It needs a server you run yourself, named in Settings › Sharing with its publish password. Nothing is sent until you press **Make link** on a note.

Then the note's title, text and pictures are locked on this device and sent to your server. The key that opens them is in the link and is not sent there. Comments, properties, linked notes and attached files are not sent. The link shows your later edits too: they go a few seconds after you stop typing, or when you leave the note or the app.

To stop a link, use **Stop sharing** in the note's Share panel, or Settings › Sharing. Deleting the note stops it as well. Making the first link adds one `delu-id` line to the top of the note's file, so the link can follow the note when you rename or move it. The web build makes no share links.

## Dictation

Voice capture is planned and not available in this build, so Delupad records no audio and no voice leaves the device. Your system keyboard's own dictation (the microphone key on a phone keyboard, Dictation on a Mac, Win+H on Windows) still works: it types into the editor like any other input, and it needs no permission from Delupad. When voice capture ships, it will say where the audio goes before it listens; a planned cloud option would use your own Groq key at api.groq.com.

## Web images

Off by default. A note with a remote image shows a placeholder; click it to load that one picture. Turn it on in Settings › General › Network and privacy to load the images a note shows, from the address in the note. The host sees your IP address and the image request, as any web page would.

## Links and web search

Clicking a link opens it in your browser; Delu sends nothing itself. "Web search" sends the selected text to the search engine you picked: Google, Bing, Baidu or DuckDuckGo.

## Updating

This build has no in-app update check. To update, quit Delupad and install the new build. On a Mac, run the beta installer again or replace the app in Applications with the new disk image. The tester guide you were sent says exactly how. An opt-in updater is built but switched off until Delupad is signed with an Apple Developer ID. When it ships, its switch will be in Settings › General › Network and privacy, off by default, checking at most once a day and sending no identifier.

## The web build

The page loads its own files from the site that served it. Your notes are kept in the browser's private file system and IndexedDB; they are not encrypted. Anything running on the same origin can read them. Clearing site data erases them, so keep real work in a folder and export it. The web build has no git sync in v1. A key is kept in the tab's memory, not in storage.

## Keys

Keys live in the macOS Keychain, Windows Credential Manager, the Linux system keychain (Secret Service where one is running) or the Android Keystore. On the web they live in the tab's memory. They are never in a note, a file in the library, an environment variable, a URL or a log line. The development keychain is for development builds only and is never in a release build.

## What never leaves

No account, analytics, crash reports, update check in this build, remote fonts or third-party assets. Logs stay on the device. The AI never writes your text: it reads and comments. The only write that follows a proposal is your own Confirm (a frontmatter key and a link).

## How to check

Settings › General › Network and privacy repeats the switches. The repository file `docs/architecture/network.md` lists every host, what it sends and the switch that turns it on; `cargo xtask guard network` fails if a shipped source names a host that is not on the allowlist.

Back to [[Welcome to Delupad]]. See also [[Meet Delu]] and [[Your files]].
