# How small models do with Zoop

**Short answer:** an 8B open model did all 18 of our desktop jobs with Zoop's small-model tools, including six it saw for the first time after the tools were finished. With Zoop's full tool set, made for large agents, the same model did 1 of 6. A 3B model manages simple jobs only.

| Model (Ollama, text only) | Jobs used while building | Second set | New jobs, first try | Full tool set, first 6 jobs |
| --- | --- | --- | --- | --- |
| **Qwen3 8B** (thinking off) | 6 of 6 | 6 of 6 (4 of 6 before fixes) | **6 of 6** | 1 of 6 |
| Llama 3.2 3B | 5 of 6 | 1 of 6 | 2 of 6 | 0 of 6 |

The third column is the fair one: nothing was changed for those jobs before they ran. The first two sets are where we found and fixed problems.

**What to pick:** a tool-calling model of about 8B or larger. It ran on a 16 GB Apple silicon Mac at 10 to 45 seconds a job with six jobs sharing the machine. Turn thinking off if you can: Qwen3 4B with thinking on wrote so much between steps that a job took minutes. With Qwen3 8B, no job needed more than about 2,000 tokens of context.

## The jobs

- **Set 1:** write and save a note · read an order's amount · turn on dark mode · change the language and apply it · fill in a sign-up form and confirm · find one phone number among 90 people
- **Set 2:** send an email · delete one of four to-dos with identical Delete buttons · copy an amount from one app into a note in another · export a PDF from the menu bar · read a phone number from a website · turn off one of three notifications
- **New jobs:** add a calendar event with a day · empty the trash and confirm · find the mute switch behind a tab · publish a blog post · change a cart quantity and read the new total · find who a phone number belongs to

## What the test is, and is not

The model talks to the real Zoop client. Behind it is a pretend desktop with small, tidy apps, so nothing on a real screen moves and every run starts the same. Each job counts only if the right thing happened (and nothing else, for deletes and switches). Each model ran each set once, at temperature 0.

Real apps are larger and messier, so expect lower numbers there. Apps that show their controls to screen readers work best. Games and custom-drawn canvases often show nothing, and need a model with vision (`--vision`).

## Run it yourself

You need [Ollama](https://ollama.com), Node 22 and the Zoop client. Nothing on your screen is touched.

```sh
ollama pull qwen3:8b
git clone https://github.com/shubham909090/Zoop && cd Zoop
git checkout zoop/rust-release-candidate
THINK=0 node rust/qa-small-model.mjs /Applications/Zoop.app/Contents/MacOS/zoop-cli qwen3:8b local
```

Add a job name such as `trash` at the end to run just one, and `SHOW=1` to watch every step. Use `remote` instead of `local` for the full tool set (with `NUM_CTX=16384`).

Tried another model? [Tell us how it did](https://github.com/shubham909090/Zoop/issues).
