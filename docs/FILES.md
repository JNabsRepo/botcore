# Make a bot from files

Use files if you want to edit, keep or share a rule and its reports. The one-line commands on the [front page](../README.md) make the same kind of bot. Choose one method.

**Did Maple Hollow get at least 5 inches of snow on Friday?** In this made-up example, the town office’s final report decides. A neighbor reports 8 inches, the office reports 6 and later corrects it to 4. You’ll see WAIT, YES and NO.

Open the folder containing `botcore`. On Linux or a Mac, paste the blocks as shown. On Windows, save each file in Notepad using just the text between the two `JSON` lines. Use `.\botcore.exe` in place of `./botcore` when you run a command.

Your rule and report files go in this folder. The next step chooses where Bot Core keeps the bot and its answers.

**1. Choose a folder for the bot.** Bot Core makes the folder and keeps the bot
and every answer in it.

```console
export BOTCORE_HOME="$HOME/snow-bot"
```

Nothing is printed. For another bot, use another folder name. On Windows, type
`$env:BOTCORE_HOME="$HOME\snow-bot"`.

**2. Save the rule.** Paste the whole block and press Enter. It makes a file
named `rule.json` and prints nothing.

```console
cat > rule.json <<'JSON'
{
  "project": "SnowBot",
  "rule": {
    "source": "TownOffice",
    "event": "MapleHollow-Friday",
    "measure": "snowfall",
    "comparison": "at-least",
    "target": 5
  },
  "unit": "inches"
}
JSON
```

**3. Start the bot.**

```console
./botcore --bot start rule.json --text
```

Look for these lines above the list of commands.

```text
SnowBot is running in the background.
TownOffice · MapleHollow-Friday · snowfall · at least 5 inches
```

**4. Enter a report from another source.** The neighbor’s blog says 8 inches. Bot Core needs you to enter the report.

```console
cat > blog.json <<'JSON'
{
  "id": "blog-1",
  "source": "NeighborBlog",
  "event": "MapleHollow-Friday",
  "measure": "snowfall",
  "status": "final",
  "value": 8
}
JSON
./botcore --bot report blog.json --text
```

The rule trusts only the town office, so the blog is set aside.

```text
WAIT · TownOffice · MapleHollow-Friday · snowfall · at least 5 inches
No matching final report yet for snowfall (inches) from TownOffice.
Counted    none
Set aside  blog-1 (other source)
```

**5. Give it the report you trust.** The town office's final number is 6.

```console
cat > town.json <<'JSON'
{
  "id": "town-1",
  "source": "TownOffice",
  "event": "MapleHollow-Friday",
  "measure": "snowfall",
  "status": "final",
  "value": 6
}
JSON
./botcore --bot report town.json --text
```

```text
YES · TownOffice · MapleHollow-Friday · snowfall · at least 5 inches
For snowfall, TownOffice reported 6 inches. The rule requires at least 5 inches.
Counted    town-1
Set aside  blog-1 (other source)
```

**6. Correct a report.** Say the town office changes its number to 4. The new
report has its own id and names the one it replaces.

```console
cat > correction.json <<'JSON'
{
  "id": "town-2",
  "source": "TownOffice",
  "event": "MapleHollow-Friday",
  "measure": "snowfall",
  "status": "final",
  "value": 4,
  "replaces": "town-1"
}
JSON
./botcore --bot report correction.json --text
```

```text
NO · TownOffice · MapleHollow-Friday · snowfall · at least 5 inches
```

Without the `replaces` line, two final reports would disagree and the answer
would be REVIEW.

**7. Look again or stop.**

```console
./botcore --bot check --text
./botcore --bot stop --text
```

`check` shows the latest answer. `stop` ends the bot and keeps everything.

```text
SnowBot has stopped. Your bot and every answer are saved.
```

## Come back later

Closing the window leaves a running bot alone. If you used `stop`, it stays stopped. Either way, the answers are saved. In a new window, go back to the folder holding `botcore` and select the same home folder.

```console
cd ~/bot-core
export BOTCORE_HOME="$HOME/snow-bot"
./botcore --bot check --text
```

Restarting the computer stops the bot, but nothing is lost. `check` will say
so. Run `./botcore --bot start --text` to carry on.

## Turn your question into a rule

| Field | What to write | In the example |
|---|---|---|
| `project` | A name for your bot | `SnowBot` |
| `source` | Who you trust to report the number | `TownOffice` |
| `event` | What happened, where and when | `MapleHollow-Friday` |
| `measure` | What is being counted or measured | `snowfall` |
| `comparison` | `at-least`, `exactly`, `more-than`, `at-most`, `less-than` or `between` | `at-least` |
| `target` | The number to compare with. For `between`, the lower one | `5` |
| `to` | Only for `between`. The higher number. Both ends count | Left out |
| `unit` | Optional. What the number is in | `inches` |

Include `source`, `event` and `measure` in each report. Copy them from the rule for a matching report. Add these three fields.

| Report field | What to write |
|---|---|
| `id` | A new name for each report, such as `town-1` |
| `status` | `final` for a finished number, `draft` for an early one. A draft never counts |
| `value` | The number that was reported |

- **Names have no spaces.** Use letters, digits, dots, dashes and underscores,
  such as `Town-Office`.
- **Put decimals in quotes.** For 4.5 inches, write `"target": "4.5"` in the rule
  and `"value": "4.2"` in a report. If the rule's number is whole and its reports
  could have decimals, put it in quotes too, such as `"target": "5"`.
- **The words must match.** A report counts only if its source, event and
  measure are the same as the rule's, letter for letter.
- **One bot checks one number from one source.** For two questions, make two
  bots in two folders.
