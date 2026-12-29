# How small models do with Zoop

**Short answer:** Qwen3 8B, a free model that reads only text, did **42 of 48** everyday jobs in the real apps and websites of a 16 GB MacBook. Half of them took under 18 seconds.

Every job starts with an empty conversation and one plain sentence, for example:

| Job | Time |
| --- | --- |
| "On the site books.toscrape.com, find the price of the book 'Sharp Objects'." | 9 s |
| "Which macOS version does this Mac have? Look in System Settings." | 12 s |
| "In the file plan.txt change the day from Tuesday to Friday and save the file." | 18 s |
| "In the folder Papers make a new folder named Archive and move the file order.txt into it." | 19 s |
| "Book a trip: Asha Rao, Lisbon, with a reminder, an aisle seat, 3 nights." | 26 s |
| "In Numbers, make a new spreadsheet with these names and points, and save it as Points." | 37 s |

## What it could not do

- **Two were our fault, and are fixed since that run:** it added a line to the wrong open file, and it renamed a folder where a new one was wanted.
- **One was a slow website** that did not answer in time.
- **Three were the model's own mistakes:** it added up two numbers wrong, read the quote and not who said it, and made up a message that was not there. Check sums and counts yourself.

We tuned Zoop with these 48 jobs, so new ones are harder: of twelve that it had never seen, it did **7** at the first try.

**Watch it when it deletes.** Asked to delete the last line of a file, it once put the whole file into the Bin. You can take a file back out of there, but let it work on copies of what matters. Since 0.8.2 Zoop asks back before it deletes a document, and before it empties a text.

## On Windows

On a cloud computer with Windows Server 2025 it did **32 of 45** jobs (three of the 48 are for a Mac only), and **9 of the 12** new ones, with the build just before 0.8.1. That computer has no graphics chip, so half of the jobs took more than two and a half minutes. At least 7 of the 13 misses were our fault, mostly from one thing: opening a `.csv` file where no app is installed for it. That is fixed in 0.8.2.

## What to pick

- **A tool-calling model of about 8B or larger.** Qwen3 8B is a 5 GB download and runs on a 16 GB Apple silicon Mac. A 3B model manages simple jobs only.
- **Thinking off, 16k context.** Half of the jobs need under 2,600 tokens, and none more than 5,300. Thinking makes each step several times slower.
- **Apps that screen readers can read work best.** Where an app draws everything itself, Zoop reads the words in its picture, so a model without vision can still click them. Fast games are out of reach.

## Run it yourself

You need [Ollama](https://ollama.com), Node 22, and Zoop with **Always allow** chosen once.

```sh
ollama pull qwen3:8b
git clone https://github.com/shubham909090/Zoop && cd Zoop
git checkout zoop/rust-release-candidate
node rust/qa-small-model-real.mjs /Applications/Zoop.app/Contents/MacOS/zoop-cli qwen3:8b
```

On Windows the client is `%LOCALAPPDATA%\Programs\Zoop\cli\zoop.exe`. The test opens apps and websites, works in a folder of its own and closes what it opened. It counts a job only if the file on the disk or the answer is right. Add job names such as `budget,trip` to run just those, and `SHOW=1` to watch every step.

The same jobs also run on Windows, on [GitHub's cloud computers](https://github.com/shubham909090/Zoop/actions/workflows/small-model.yml). Anyone can read the log of every step there.

<details>
<summary><b>The older test: 18 jobs on a pretend desktop</b></summary>

Nothing on the screen moves here, and every run starts the same. Six of the 18 jobs were new to us and to the model: written after we had tuned on the other twelve.

| Model (text only) | Jobs done | New jobs, first try | With our tools for big models, first 6 |
| --- | --- | --- | --- |
| **Qwen3 8B** | 18 of 18 | 6 of 6 | 1 of 6 |
| Llama 3.2 3B | 8 of 18 | 2 of 6 | 0 of 6 |

```sh
THINK=0 node rust/qa-small-model.mjs /Applications/Zoop.app/Contents/MacOS/zoop-cli qwen3:8b local
```

</details>

Tried another model? [Tell us how it did](https://github.com/shubham909090/Zoop/issues).
