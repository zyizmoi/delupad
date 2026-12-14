# Delupad landing page: copy

Rules: short, concrete, plain English a first-time user understands. Show, don't tell: a line stays only if the picture, motion or layout cannot say it. Introduce Delu before using the name. Write "Delupad". Three banned words and phrases (the edge-of-page word in any form, the "reads a…long" phrase, and the old fork name) appear nowhere on the site; `bun run check:copy` checks.

## Every line on the page now

| Where | Line | Why it stays |
| --- | --- | --- |
| Page title | Delupad. The writing app that asks questions. | Search results and tabs have no picture. |
| Meta description | Delupad is a writing app with a reader built in. It asks hard questions about your draft and never writes a word. Plain Markdown files, no account. | Same. |
| Nav | Beta | One word to the platform table. |
| Hero headline | **You write. It asks.** | The page's one promise. |
| Hero lede | **Delupad is a writing app. Delu, the reader inside, asks about your draft and never writes a word of it.** | The picture cannot say what kind of app this is, cannot introduce Delu by name, and cannot show something that never happens. |
| Hero buttons | **Where it runs** · **Meet Delu** | Two jumps. "Get the beta" went: nobody can get it yet. |
| Delu scene | **Meet Delu.** | The name, once, as a heading. The underlines and question cards do the rest. |
| Delu scene | The sample draft and five questions | They are the picture. The labels are the app's own. |
| Your own AI (end of Meet Delu) | **Use your own AI, or none. Nothing is sent until you say yes.** | The one line the Add AI card cannot say: the app works with no AI, and nothing leaves before consent. Candidates: "Use your own AI: sign in with your ChatGPT plan, or add a key." (the card already shows that), "Bring your own AI." (sounds like jargon to a first-time reader), "Your AI, your key." (says nothing about using none). |
| Add AI card | **Add AI** · ChatGPT, *Sign in with your ChatGPT plan* · OpenAI, *Add a key* · Anthropic, *Add a key* · OpenCode Zen, *Add a key, pay as you go* · OpenCode Go, *Your Go plan* · *Not connected* | The app's own connect rows (Settings › Delu AI, Getting started), rebuilt in HTML. Names are plain text with the app's letter tiles, no logos. No prices. |
| Pad | **Writes nothing. Questions everything.** | The claim the struck buttons prove. |
| Pad | ~~Rewrite~~ · ~~Continue writing~~ · ~~Make it shorter~~ | The picture. |
| Graph | **See where your ideas disagree.** | Tensions are what only Delupad has. |
| Graph captions (wide screens) | **Every link** · **Only tensions** | Name the two states of the crossfade, two words each. |
| Speed | **Opens before you lose the thought.** | "Fast" in the writer's terms. |
| Speed panel | **Press ⌘K** | The shortcut the panel answers to. |
| Files | **Your notes are just files.** | The tree shows the files. |
| Files | **No account. No telemetry. Nothing leaves your device unless you turn it on.** | Absences cannot be pictured. |
| Beta | **Where it runs.** | Heading for the table. |
| Beta table | macOS, Windows, Linux, Android: **Internal beta** · iOS, Web: **Coming soon** | Status from the brief. Screen readers also get the exact sentence as the table caption: "macOS, Windows, Linux and Android are in internal beta; iOS and web are coming soon." |
| Footer | **Go on. Write something worth arguing with.** · MIT licence · Back to top | The sign-off and two facts. |

## Cut in the final pass, and why

| Where | Cut | Why |
| --- | --- | --- |
| Hero lede | "with a reader built in. It reads your draft and asks what a sharp friend would. It never writes a word for you." | Three sentences became one. The picture under it already shows a question beside a draft. |
| Hero button | "Get the beta" | There is no download to get. Now "Where it runs". |
| Hero link | "Meet the reader" | Now "Meet Delu", since the lede introduces the name. |
| Meet Delu | "Delu is the reader inside Delupad. Finish a paragraph and Delu reads it, then asks about the weak spots. There are five kinds of question, and each has its own underline." | The scene draws each underline and brings its question, one kind at a time. |
| Meet Delu | "Sample questions on a note from the demo library." | Small print the scene does not need; the file path above the draft says it is a note. |
| Pad | "Most AI writing tools offer to write for you. Delu can't. There is no rewrite button and no autocomplete. It can only ask, so every word on the page is yours." | The struck-out buttons say it. |
| Pad | "What you can say back" with Fair point · Argue back · Dismiss | The hero picture already shows the three answers on a real question. |
| Graph | "The Graph draws every note as a dot and every link as a line. When two notes pull against each other, the line between them is marked as a tension. Delu can suggest a link. It counts only if you confirm it." | The capture shows dots and lines; the crossfade to "Only tensions" shows the tension lines. |
| Graph (phones) | "One group of notes, with three tensions" | The cropped picture shows exactly that. |
| Speed | "Delupad is a native app, written in Rust on GPUI, the engine that draws the Zed code editor. There is no web browser hiding inside it. It starts in a blink, keeps up with fast typing, and does nothing at all while you stop to think." | Folded into the first fact ("Native, written in Rust"); the typing panel shows keeping up. |
| Speed | "Native on every platform" | Replaced by "Native, written in Rust", which carries the cut paragraph's one fact. |
| Speed panel | "Any note, as fast as you can type its name." | The panel types "bench" and the notes appear. |
| Files | "Every note is a plain .md file in a folder you choose. Open it in any editor. Back it up however you like." | The folder tree of .md files shows it. |
| More | "There's more on the pad." and the four cards: Focus mode ("Hide everything but the page. Delu naps until you're done."), Phone layout ("The same app, sized for one hand."), Voice notes ("Say it now. It's filed as a note you can edit later."), Getting started ("A few short screens, then you're writing.") | The owner asked for the cards to go. The phone layout is already the hero picture on phones. Voice notes and Getting started had no picture worth keeping. |
| Beta | "The beta is small for now.", the platform sentence as a paragraph, "Testers are invited by hand while the rough edges come off. The beta notes say what works today, what you need to bring, and what happens to your files.", the "Read the beta notes" button | The owner asked for a plain platform table and no beta notes. |
| Beta notes page (/beta/) | The whole page: "The beta, in plain words." and its five items | Same. |
| Footer | "Beta notes" link | The page it pointed to is gone. |

## Cut in the last pass (14 Dec 2026, after the owner's review)

| Where | Cut | Why |
| --- | --- | --- |
| Focus section | "Just the page." and the Focus mode capture | Owner: "what even is the point of this". As a still, the faded paragraphs read as a broken page and the small labels can't be read. Nothing replaces it. |
| Speed | "Native, written in Rust" · "Drawn by your graphics card" · "Idle when you are" | Words explaining the section. The typing panel carries it: the note is found as the letters land. |
