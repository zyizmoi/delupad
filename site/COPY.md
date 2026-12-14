# Delupad landing page: copy

Rules from the brief: short, concrete, plain English a first-time user understands. Whimsy in tone, never in meaning. Introduce Delu; never assume it. Write "Delupad". Three banned words and phrases (the edge-of-page word in any form, the "reads a…long" phrase, and the old fork name) appear nowhere on the site.

Each block lists the candidates, the pick (✔) and why.

## Page title and description

- ✔ **Title:** Delupad. The writing app that asks questions.
- **Description:** ✔ Delupad is a writing app with a reader built in. It asks hard questions about your draft and never writes a word. Plain Markdown files, no account.

## Hero

Headline:
1. The writing app that argues back.
2. Writes nothing. Questions everything.
3. ✔ **You write. It asks.**
4. Think harder. Type it yourself.

Why 3: four words, and both halves are literally true. It is also what the app says on its own first screen ("You write. Delupad asks questions."). 1 is livelier, but "Argue back" is the writer's button in the app, not Delu's. 2 is kept for the section where it has room to be explained.

Lede:
1. Delupad is a writing app that reads your drafts and questions them.
2. ✔ **Delupad is a writing app with a reader built in. It reads your draft and asks what a sharp friend would. It never writes a word for you.**

Buttons: ✔ **Get the beta** · ✔ **Meet the reader** (rejected: "Learn more", "See how it works": say nothing).

## Meet Delu

Headline:
1. An AI that only asks.
2. ✔ **Meet Delu.**
3. Your first reader.

Why 2: the name needs one clean introduction, and the next sentence says what it is.

Body: ✔ **Delu is the reader inside Delupad. Finish a paragraph and Delu reads it, then asks about the weak spots. There are five kinds of question, and each has its own underline.**

The five kinds use the app's own labels: Unstated assumption · Counterpoint · Strongest opposing view · Fallacy · Contradicts an earlier note.

The draft is from the demo library ("Cities should build for the tired"). The questions are samples written for this page, in the form the app uses:

- Unstated assumption: Kinder for whom? This takes it as given that everyone wants the same thing from a street.
- Counterpoint: Benches alone, or benches with shade and a safe crossing? Which one does the work?
- Contradicts an earlier note: "Put a bench outside every third doorway." (A street is a room without a ceiling, 18 Nov.) Every third doorway, or every hundred metres?
- Strongest opposing view: The best case against you: money spent on benches is money not spent on buses. Can you answer that?
- Fallacy, appeal to motive: Their motive doesn't make their worry wrong. What is the worry, and is it true?

Closing line under the scene: ✔ **Sample questions on a note from the demo library.**

## It never writes

Headline:
1. Your words. All of them.
2. ✔ **Writes nothing. Questions everything.**
3. No ghostwriter.

Body: ✔ **Most AI writing tools offer to write for you. Delu can't. There is no rewrite button and no autocomplete. It can only ask, so every word on the page is yours.**

Struck out: Rewrite · Continue writing · Make it shorter.
Kept: ✔ **What you can say back:** Fair point · Argue back · Dismiss.

## Graph

Headline:
1. A map of your mind.
2. ✔ **See where your ideas disagree.**
3. Every note, connected.

Why 2: 1 and 3 fit every notes app. Tensions are the part only Delupad has.

Body: ✔ **The Graph draws every note as a dot and every link as a line. When two notes pull against each other, the line between them is marked as a tension. Delu can suggest a link. It counts only if you confirm it.**

Captions: ✔ **Every link** · ✔ **Only tensions**

## Speed

Headline:
1. Fast. Really.
2. Native, so it flies.
3. ✔ **Opens before you lose the thought.**

Why 3: it says fast in terms of what the writer cares about, with no number to check.

Body: ✔ **Delupad is a native app, written in Rust on GPUI, the engine that draws the Zed code editor. There is no web browser hiding inside it. It starts in a blink, keeps up with fast typing, and does nothing at all while you stop to think.**

Three facts: ✔ **Native on every platform** · ✔ **Drawn by your graphics card** · ✔ **Idle when you are**

Under the command panel: ✔ **Press ⌘K. Any note, as fast as you can type its name.**

## Your files

Headline:
1. ✔ **Your notes are just files.**
2. Own your words.
3. No lock-in.

Body: ✔ **Every note is a plain .md file in a folder you choose. Open it in any editor. Back it up however you like. There is no account and no telemetry, and nothing leaves your device unless you switch it on.**

## More

Headline:
1. And a few more things.
2. ✔ **There's more on the pad.**

- ✔ **Focus mode.** Hide everything but the page. Delu naps until you're done.
- ✔ **Phone layout.** The same app, sized for one hand.
- ✔ **Voice notes.** Say it now. It's filed as a note you can edit later.
- ✔ **Getting started.** A few short screens, then you're writing.

## Beta

Headline:
1. Download Delupad.
2. ✔ **The beta is small for now.**
3. Coming soon.

Why 2: there is no download yet, and the page should say so plainly.

Platform line, exact wording from the brief: ✔ **macOS, Windows, Linux and Android are in internal beta; iOS and web are coming soon.**

Body: ✔ **Testers are invited by hand while the rough edges come off. The beta notes say what works today, what you need to bring, and what happens to your files.**

Button without a beta URL: ✔ **Read the beta notes** (goes to `/beta/`). With `betaUrl` set in `src/config.ts`: ✔ **Download the beta**, with the notes as the second link.

## Footer

Closing line:
1. Write something.
2. ✔ **Go on. Write something worth arguing with.**
3. Sweet dreams.

Small print: Delupad · MIT licence · Beta notes · Back to top

## Beta notes page (/beta/)

Headline: ✔ **The beta, in plain words.**

- **Where it runs.** macOS, Windows, Linux and Android are in internal beta; iOS and web are coming soon.
- **Who can get it.** For now, testers are invited by hand. When the beta opens, the button on the home page becomes a download.
- **What you bring.** Your own AI provider. Delu makes no reads until you connect one in Settings, and a sheet names the host before the first read.
- **What stays put.** Your notes are plain .md files in a folder you pick. Delupad has no account and no telemetry.
- **What to expect.** An early build with rough edges. Your notes stay ordinary files, so any backup or sync tool you already use works with the folder.
