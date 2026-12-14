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
| Hero moment | *Essays/Benches.md* · **Every street should have a bench every hundred metres. People walk further when they know they can rest.** <u>A bench is the cheapest way to bring a street to life.</u> · **Counterpoint**: **Plenty of streets have benches and still empty out after dark. Is it the bench that brings people, or what is around it?** · Fair point · Argue back | One moment that makes sense alone: a plain claim, its underline, and a question about only what is on screen. The kind label and the two buttons are the app's own. Candidates below. |
| Meet Delu, real picture | **In Delupad** | Says the picture is the real app, after the recreations around it. |
| Delu scene | **Meet Delu.** | The name, once, as a heading. The underlines and question cards do the rest. |
| Delu scene | The sample draft and five questions | They are the picture. The labels are the app's own. |
| Your own AI (end of Meet Delu) | **Use your own AI, or none. Nothing is sent until you say yes.** | The one line the Add AI card cannot say: the app works with no AI, and nothing leaves before consent. Candidates: "Use your own AI: sign in with your ChatGPT plan, or add a key." (the card already shows that), "Bring your own AI." (sounds like jargon to a first-time reader), "Your AI, your key." (says nothing about using none). |
| Add AI card | **Add AI** · ChatGPT, *Sign in with your ChatGPT plan* · OpenAI, *Add a key* · Anthropic, *Add a key* · OpenCode Zen, *Add a key, pay as you go* · OpenCode Go, *Your Go plan* · *Not connected* | The app's own connect rows (Settings › Delu AI, Getting started), rebuilt in HTML. Names are plain text with the app's letter tiles, no logos. No prices. |
| Pad | **Writes nothing. Questions everything.** | The claim the struck buttons prove. |
| Pad | ~~Rewrite~~ · ~~Continue writing~~ · ~~Make it shorter~~ | The picture. |
| Graph | **See where your ideas disagree.** | Tensions are what only Delupad has. |
| Graph captions | **Every link** · **Only tensions** (wide screens) · **Only tensions** (phones) | Name what is shown, two words each. |
| Graph, phones | Switch: **Every link** · **Only tensions**. Note names in the drawing: **A street is a room without a ceiling** · **Against the lively street** | The same two views as the desktop crossfade, as a tappable switch. Until the first tap the picture moves between them by itself, so it reads as interactive with no instruction. The notes are a real tension from the demo library. |
| Speed | **Opens before you lose the thought.** | "Fast" in the writer's terms. |
| Speed | **Never stutters, even on an old laptop. Your battery barely notices.** | What the reader gets, not how: smooth writing, an old machine is fine, the battery lasts. The heading already covers opening at once, and the panel shows it. |
| Speed | **Built in Rust on GPUI, the UI framework behind the Zed editor.** (small type; Zed links to zed.dev, plain type, no logo) | The one line that names the technology, as a footnote for readers who want the reason. GPUI is a UI framework, not an "engine". |
| Speed panel | **Press ⌘K** | The shortcut the panel answers to. |
| Files | **Your notes are just files.** | The tree shows the files. |
| Files | **No account. No telemetry. Nothing leaves your device unless you turn it on.** | Absences cannot be pictured. |
| Beta | **Where it runs.** | Heading for the table. |
| Beta table | macOS, Windows, Linux, Android: **Internal beta** · iOS, Web: **Coming soon** | Status from the brief. Screen readers also get the exact sentence as the table caption: "macOS, Windows, Linux and Android are in internal beta; iOS and web are coming soon." |
| Footer | **Go on. Write something worth arguing with.** · MIT licence · Made by **Delupad contributors** · Back to top | The sign-off, the licence, the credit (linked to example.com, same tab), and the way back up. |
| Footer | **This site counts anonymous clicks. The app sends nothing.** | Honest about the one thing the site does collect, and keeps it apart from the app's promise. README.md lists exactly what is counted. |

## Hero moment candidates (14 Dec 2026)

Judged on: a claim anyone gets in seconds, a counterpoint that answers only what is on screen, a question rather than a correction, plain words, no em dashes.

| Draft (claim underlined) | Counterpoint | Verdict |
| --- | --- | --- |
| Every street should have a bench every hundred metres. People walk further when they know they can rest. <u>A bench is the cheapest way to bring a street to life.</u> | Plenty of streets have benches and still empty out after dark. Is it the bench that brings people, or what is around it? | **Picked.** The claim is plain and a little too sure; the question is fair, concrete, and answerable from the screen. It also fits the demo's essays about streets. |
| <u>Phones are ruining conversation.</u> At dinner, everyone looks down. Nobody listens any more. | People talked past each other long before phones. Is it the phone, or the company? | Clear, but a tired topic, and the second half sounds glib. |
| <u>Working from home makes people lonely.</u> The office gave us people to talk to without trying. | Some offices are lonely too. Is it where you work, or who you get to talk to? | Good, but it touches people's jobs; it can read as a stance. |
| Breakfast is the most important meal of the day. <u>Skip it and you will be tired by ten.</u> | Many people skip breakfast and feel fine. What else could make you tired by ten? | Easy to follow, but the claim sounds like advice, not a draft. |
| <u>Cities should ban cars from the centre.</u> Streets would be safer and calmer. | Who still needs to drive in: deliveries, people who cannot walk far? | Strong, but it starts an argument the page does not need. |

The first version used a sentence from the demo note "A street is a room without a ceiling" with its own counterpoint ("Your own count has a square with thirty places to sit…"). Cut: the question pointed at context a visitor never saw.

## Speed lines: before and after (14 Dec 2026)

| Before | After | Why |
| --- | --- | --- |
| "Native, written in Rust" · "Drawn by your graphics card" · "Idle when you are" (cut in the final pass) | **Never stutters, even on an old laptop. Your battery barely notices.** | The owner: copy should say what the reader gets, not what the app does. No mechanisms ("GPU", "drawn by", "native", "idle"). |
| "Fast when you write. Fast asleep when you don’t." (picked for a few minutes, never merged) | Same line as above | "Fast asleep" still describes the app idling, a mechanism; the reader cares that the battery lasts and old machines keep up. |
| "Built in Rust on GPUI, the engine behind the Zed editor." | **Built in Rust on GPUI, the UI framework behind the Zed editor.** | GPUI is a UI framework, not an engine; "GPU-accelerated" dropped as a mechanism word. Kept small, as the one footnote that names the technology. |

Outcome-line candidates: "Opens at once. Nothing stutters, nothing drains." (drains is vague) · "Smooth on any laptop, easy on the battery." (good, a little generic) · "Your laptop stays cool. Your writing stays smooth." (nice, but cool is the less common worry) · "Starts when you do, keeps up as you type, and lets your battery be." (long) · **"Never stutters, even on an old laptop. Your battery barely notices."** (picked: two concrete outcomes, the old-laptop detail makes "smooth" believable, the second half is friendly).

### Earlier candidates for the light half

Judged as a product editor would: one idea a non-technical reader gets at once, true, friendly, no jargon, and no repeat of the GPUI line under it.

| Candidate | Verdict |
| --- | --- |
| Opens in a blink. Barely touches your battery. | Clear and true, but the heading already says "opens", so the first half repeats it. |
| Fast as a native app, light as a text file. | "Native app" is jargon; "light as a text file" sounds clever but says little. |
| Smooth on the GPU, gentle on your battery. | "GPU" is jargon, and the GPUI line under it already says it. |
| Quick to open, smooth as you type, easy on your battery. | Covers everything, reads like a list. |
| Every letter lands at once. Stop typing and it rests. | Concrete and true, but "rests" is soft; the light half is vague. |
| Keeps up with your fastest typing, and rests when you pause. | Same idea, longer. |
| Light on your battery, quick on every key. | Neat, a little flat. |
| Fast when you write. Fast asleep when you don’t. | Picked first, then replaced: the owner asked for outcomes, not what the app does. |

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
| Speed | "Native, written in Rust" · "Drawn by your graphics card" · "Idle when you are" | Words explaining the section. Later the owner asked for the Rust and GPUI message back, and found "Idle when you are" said nothing; the two Speed lines above replace these. |

## Phones and links (14 Dec 2026)

- Carousel region label (screen readers): "Delu’s questions about the draft. On small screens, swipe or use the arrow keys for the next one."
- Each card's accessible name: "n of 5: <kind>", for example "2 of 5: Counterpoint".
- Each underline's accessible name: "<kind>: see Delu’s question", for example "Unstated assumption: see Delu’s question".
- The collage caption stays "In Delupad".

## No repeated beats (14 Dec 2026, owner)

The hero owns one idea: you write, one underline draws, one question arrives. Meet Delu shows only what the hero could not. Cut or changed:

| Where | Was | Now | Why |
| --- | --- | --- | --- |
| Hero draft, first sentence | "Every street should have a bench every hundred metres." | "Every street needs somewhere to sit." | "a bench every hundred metres" is the Meet Delu draft's claim; it now appears there only |
| Hero question | "Plenty of streets have benches and still empty out after dark. Is it the bench that brings people, or what is around it?" | "Cheapest compared with what? A wider pavement or a safe crossing may cost less and bring more people." | The real-app capture in Meet Delu makes the same point (thirty seats, three people after dark) |
| Meet Delu carousel | A Counterpoint card ("Benches alone, or benches with shade and a safe crossing? Which one does the work?") and its underline | Cut. Four kinds: Unstated assumption, Contradicts an earlier note, Strongest opposing view, Fallacy | The hero already shows a Counterpoint |
| Meet Delu, Strongest opposing view | The question only | Adds an argue-back thread. You: "A bench costs less than a week of running one bus." Delu: "Good answer. Where does that number come from?" | Arguing back is something the hero cannot show |
| Promise title | "Writes nothing. Questions everything." | "No button writes for you." | It restated the hero's "It asks." and "never writes a word of it"; the struck-out buttons are the new part |
| Add AI card (owner) | Five provider rows with letter tiles and "Not connected" | "Works with OpenAI, Anthropic and OpenCode. More coming soon." | The list said more than it needed; "OpenAI" covers both the ChatGPT plan and API keys |

Kept on purpose: the real-app shot (desktop) and crops (phones) in Meet Delu. They show a Counterpoint with Fair point and Argue back, which the hero also shows, but they are the proof that the app looks like the page.

Checked and not repeated: Graph (tensions between notes), Speed (⌘K finding "bench" notes is search, not a question), Files, Beta, footer line.
