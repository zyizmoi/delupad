# Delupad landing page: copy

Rules: short, concrete, plain English a first-time user understands. Show, don't tell: a line stays only if the picture, motion or layout cannot say it. Introduce Delu before using the name. Write "Delupad". Three words are banned from the copy; `bun run check:copy` checks. No em dashes. `localAi` in `src/config.ts` switches one line, the provider line (see README), and it must match what the app ships.

## Every line on the page now

| Where | Line | Why it stays |
| --- | --- | --- |
| Page title | Delupad. The writing app that asks questions. | Search results and tabs have no picture. |
| Meta description | Delupad is a writing app with a reader that pushes back. It asks hard questions about your draft and never writes a word. Plain Markdown files, no account. | Search results have no picture. |
| Nav | Beta | One word to the platform table. |
| Hero headline | **You write. It asks.** | The page's one promise. |
| Hero lede | **A writing app with a reader that pushes back. Your ideas get sharper, and every word stays yours.** | What it is, what it does for your ideas, and that the words stay yours. |
| Hero buttons | **Meet Delu** · **Try it without AI** | Two jumps to things the visitor can use now: the questions, and the small app. |
| Meet Delu heading | **What does it ask?** | The section's question, answered by the scene under it. |
| Meet Delu body | **Delu, the AI reader in Delupad, asks what a good editor would.** | Introduces Delu under its name, as the AI reader. |
| The draft | **A home for everyone** · Everyone should be able to afford a home near their work. **Rents only fall when cities build more.** Young families are moving away, and schools are losing classes. **Build wherever people need homes. The neighbours will get used to it.** **People who object to new homes only care about their house prices.** | A short opinion piece worth arguing with: fair housing pulling against green land. Delu questions the reasoning (who the homes go to, the two notes against each other, the neighbour's light, the people instead of their reasons), never the writer's values, and each exchange ends with the writer's case stronger. |
| Question cards | **Unstated assumption** · This counts on the new homes going to people who need them. How would you make sure they do? · Keep a share for local families. · Does the draft say so yet? | The claim "rents fall when cities build more" assumes the new homes reach the people who need them. |
| | **Contradicts an earlier note** · "No more building on green land." · Leave the fields alone · 12 Oct · You care about both. How do they fit together? · Build on old car parks first, and leave the fields. · Then your two notes agree after all. Worth saying here? | The writer holds both notes; Delu asks how they fit, and the answer leaves the case stronger. |
| | **Strongest opposing view** · A neighbour may worry about losing their light. What would you tell them? · We'd build no higher than the street is now. · That's a promise they can hold on to. Will you make it here? | The strongest fair objection, answered with a promise. |
| | **Fallacy: ad hominem** · This is about the people, not their reasons. Which of their worries can you answer? · Traffic. The homes are on a bus route. · That speaks to them directly. Where would it fit? | The draft attacks the objectors; Delu points at their reasons, and the writer answers one. |
| Player labels | *n of 4* · *Pause* / *Play* / *Next question* (accessible names) | The app's own controls. |
| Does it write for me? | **Never.** · Rewrite · Continue writing · Make it shorter (struck out) | The claim the struck buttons prove. "Never." is the whole answer. |
| Does it write for me?, provider line | **Use your own AI provider, or a local model on your computer.** · **Nothing is sent until you say yes.** | `localAi` is false today, so the first line reads "Use your own AI provider."; true adds the local model, as written here. |
| Graph heading | **What if my notes disagree?** | The section's question. |
| Graph body | **When two notes say opposite things, Delu points out the tension.** | Names the one thing only Delupad has, in Delu's word for it. |
| Graph switch and key | **Every link** · **Only tensions** · Tension · Link · Shared tag | Name what is shown, two words each. The drawing's labels are the ten opinion pieces and the two tensions between them. |
| Try it heading | **What can I do without AI?** | The section's question, answered by the small app under it. No explanatory lines: the hints inside the app ("Find a note. Try "run"", "Type @ to link, # to tag") do that work. |
| Small app | Find a note · ⌘K · This week and the other seven notes (Morning runs, Evening runs, Winter training, Spring 10k, Running kit, Trains to work, Station flat) with their to-dos, lines and tags · Write in this note · Linked here | The app's own words, rebuilt. The notes are one person's week: trains, runs, kit, a flat by the station. Nothing there is criticised. |
| Asked this before? | **Asked this before? See where.** · **Delupad links questions that mean the same thing, even in different words.** | Says what the feature does without the mechanism. |
| Asked this before?, local lines | **No LLM required.** · **Runs on your device after one small download.** | Always shown: they are about finding similar notes, which Delupad does on the device without an LLM. |
| Asked this before?, chips | Is it easier to run before work or after work? · Is a brighter headtorch worth it for running in the dark? · Should I pay more rent for a flat near the station? | Each chip puts that question in the open note; the pair beside it shows the same question in other words, in its older note (Evening runs, in October; Running kit, in November; Station flat, in December). |
| Will it keep up? | **Opens before you lose the thought, and stays light on battery.** · **Built in Rust on GPUI, the UI framework behind the Zed editor.** (Zed links to zed.dev) · four thought clouds over the pad sheet | User outcomes first, no numbers. The technology line stays, small, named once: Rust, GPUI, Zed. The clouds are decorative (aria-hidden): the thoughts leaving and landing say in pictures what the heading says in words. |
| Where do my notes live? | **In a folder you choose, as plain Markdown files any editor can open.** · Notes/ (Essays/ with the two opinion pieces, then the eight everyday notes) · the open note as Markdown | The tree shows the files; the heading names the format. The file view follows the small app above it, with the visitor's own additions highlighted. |
| Where do my notes live?, closing line | **There's no account, and your writing stays on your device unless you turn on AI or sync.** | The one plain sentence about where words go. |
| Where does it run? | **Where does it run?** · macOS, Linux, Android: **Closed beta, by invitation** · Windows, iOS, Web: **Coming soon** | Says who can get it. Windows has no build yet, so Coming soon like iOS. There is no way to ask yet, so no email or form. |
| Footer | **Go on. Write something worth arguing with.** · MIT licence · Made by **Delupad contributors** · Back to top | No link under the sign-off: the platform table is right above it, so a link to it did nothing on a tall window. |
| Footer note | **This site counts anonymous visits and clicks.** | What the site does. README lists exactly what is counted. |
| Share picture | You write. It asks. · A writing app with a reader that pushes back · the draft's claim and its Unstated assumption card | The link preview carries the same promise and one real question. |

## Sample notes

One person wrote everything above. The draft and the big Graph hold their opinion pieces, where Delu has something to ask; the small app holds everyday notes, where nothing is criticised. The piece argues for building homes where people need them; the tension partner argues for leaving green land alone; the second tension is flying less against travel.

The sample data lives in `src/bench-data.ts` (the eight notes and the three questions) and in `src/pages/index.astro` (the draft and its four questions). The page renders the bench's opening state from that data, so the no-script page is finished.

## Screen-reader names

- Carousel region label: "Delu's questions about the draft."
- Each card's accessible name: "Unstated assumption", "Contradicts an earlier note", "Strongest opposing view", "Fallacy: ad hominem".
- Each underline's accessible name: "<kind>: see Delu's question".
- Graph switch group: "What the Graph shows". Map group: "Graph: your notes and the lines between them. Choose a note to open it."
- Question chips group: "Put one of these questions in your note".
