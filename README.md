# Bot Core checks reported numbers against a contract’s rule

Which source does a Kalshi or Polymarket contract name, and what number would settle it as Yes? Enter those terms in Bot Core, then add the numbers each source reports.

A bot here is a rule you save. Each time you enter a figure, Bot Core shows which reports counted, which it set aside, and why. It can’t fetch or verify the numbers, send alerts, or place orders.

**Did Maple Hollow get at least 5 inches of snow on Friday?**

In this fictional town, the rule calls for the town office’s final snowfall figure. A neighbor reports 8 inches. Bot Core says **WAIT**. The office reports 6, so the answer is **YES**.

If the office also reports 4 inches as final, the two reports conflict. Bot Core says **REVIEW**. If the office confirms that 4 replaces 6, mark the second report as a correction. Now the total is below 5 inches, so the answer changes to **NO**.

Bot Core is free and open source, written in Rust under the Apache License 2.0. Use it in a browser or download it for Windows, Mac, or Linux. You don’t need an account, a key, or coding experience. You must be at least 18. See the [Sloppy Stakes Terms](https://sloppystakes.co/terms).

**[Try the snow example in your browser](https://sloppystakes.co/edge/bot-core/try)** · [Already downloaded it? Make your first bot](#make-your-first-bot)

**[Download Bot Core free (ZIP)](https://github.com/JNabsRepo/botcore/archive/refs/heads/main.zip)** · [Windows](#set-it-up-on-windows) · [Linux or Mac](#set-it-up-on-linux-or-a-mac)

**Coming from the browser?** Press **Copy this bot** and save the lines in a note. After setup, run them in order in the program folder. On Windows, replace `./botcore` with `.\botcore.exe`. Optional paid packs require the download.

AI assistants should read [LIMITS.md](LIMITS.md) before planning a bot.

**Why a separate Python program sent the same alert twice**

In our Dec. 12 test, a Python program sent three price alerts. The third alert arrived, but the reply confirming delivery never made it back. When the program restarted, it sent the same alert again. The receiver counted it twice.

[See the restart test](https://sloppystakes.co/edge/tested/runs/run-2026-12-12-local-persistent-1), then [try the offline example](https://github.com/JNabsRepo/botcore/tree/main/examples/offline-alert-starter-v1). At step 7, the receiver saves an event. At step 8, the same ID comes back. Check the saved records. There’s still one entry for that event.

## Pick your way in

| What you want | Where to start |
|---|---|
| No download, including on a work laptop | [Use it in your browser](#use-it-in-your-browser) |
| A chat to run it for you | [Set it up in ChatGPT](#set-it-up-in-chatgpt) |
| The program on your computer | [Set it up on Windows](#set-it-up-on-windows) or [set it up on Linux or a Mac](#set-it-up-on-linux-or-a-mac) |
| Help from Claude Code, Codex or another agent | [Let your AI agent run it](#let-your-ai-agent-run-it) |
| One number from a public page every hour | [Use the separate reader](docs/READ-PAGE.md) while your computer is awake |
| Another device | [Set it up on a Chromebook](#set-it-up-on-a-chromebook) or see [what works on a phone](#what-works-on-a-phone) |

Bot Core can’t verify a report, fetch a number, send a message or connect to a market. The separate `read-page` program can [read one number from one web page](docs/READ-PAGE.md). Bot Core needs no network, paid data, database, key or AI service. Keep passwords and keys out of bots and chats.

## Use it in your browser

1. Open https://sloppystakes.co/edge/bot-core/try and press **Fill in an example**.
2. Check the rule. Maple Hollow Office is the source that counts.

   | Box on the page | In the example |
   |---|---|
   | **Who do you trust to report the number?** | Maple Hollow Office |
   | **What is it about?** | Maple Hollow Friday |
   | **What’s being counted or measured?** | snowfall |
   | **The answer is yes when it’s…** | at least this number. The other choices are more than, exactly, at most, less than and between two numbers |
   | **Number** | 5 |
   | **Unit** | inches |

3. Press **Make my bot**. Look for the rule above the report boxes.
4. In **Who reported it?** type `Neighbor Blog`. In **What number did they give?** type `8`. Press **Tell my bot**.

   <img src="docs/images/first-report.png" width="600" alt="Report form with Neighbor Blog as the source, 8 as the number and the early report box unchecked.">

The bot sets the blog aside.

```text
WAIT
No matching final report yet for snowfall (inches) from Maple-Hollow-Office.
Counted    none
Set aside  Neighbor-Blog-1 (other source)
```

Now enter `Maple Hollow Office` and `6`. Press **Tell my bot** again.

```text
YES
For snowfall, Maple-Hollow-Office reported 6 inches. The rule requires at least
5 inches.
Counted    Maple-Hollow-Office-1
Set aside  Neighbor-Blog-1 (other source)
```

If you choose **exactly this number**, 6 misses the target of 5. The answer would be NO. For a preliminary report, check **It’s an early number. The final one comes later.**

### Let an AI chat fill in the boxes

<details>
<summary>Copy the prompt and replace the question at the end</summary>

The page also has this under **Have an AI chat fill in the boxes**.

> Make me one link that opens my question as a Bot Core rule. After `#new`, put
> a `/` before each of these: who reports the number, what it's about and when,
> what's being measured, the comparison, the number and its unit. The comparison
> is at-least, more-than, exactly, at-most, less-than or between. Use a dash for
> every space and leave out apostrophes and commas. Over 5 or above 5 is
> more-than/5, so 5 itself is no. 5 or more is at-least/5, so 5 is yes. Follow
> my question, not the number that came in. If I'm asking whether something
> happened, count it, such as parcels-delivered/at-least/1. For a game's total,
> add both scores, so 3 to 1 is 4. For how much a side won by, take one from the
> other, so it's 2. For a time, count seconds, so under 4 hours is
> less-than/14400/seconds and 3:58:21 is 14301. For a fall, use a minus, so down
> 5% or more is at-most/-5. Write each number as it was said, such as 5 or 4.5,
> with no commas and nothing joined to it. This link asks if Maple Hollow got at
> least 5 inches of snow on Friday, by the town office:
> https://sloppystakes.co/edge/bot-core/try#new/Maple-Hollow-Office/Maple-Hollow-Friday/snowfall/at-least/5/inches
> Ask me who I trust to report the number if I haven't said. If I tell you what
> someone reported, add it to the end, like &tell/Maple-Hollow-Office/6, once
> for each report. If the final number is still to come, end that one with
> /draft, like &tell/Maple-Hollow-Office/6/draft. If a later final number
> corrects an earlier one, add both. End the later one with /replaces/, the
> source and which of its reports was wrong, so -1 is its first, like
> &tell/Maple-Hollow-Office/6&tell/Maple-Hollow-Office/4/replaces/Maple-Hollow-Office-1.
> If their number is in another unit than my rule, put the unit after it, like
> &tell/Airport/84/F, and tell me to press the button the page gives me. For a
> range, write between/40/and/45 in place of at-least/5. Both 40 and 45 count as
> yes. If one end doesn't count, write more-than/40/and/at-most/45 or
> at-least/40/and/less-than/45. The link fills in the boxes, so tell me to check
> them and press Make my bot. The bot gets every report in the link then, so
> tell me not to type one again.
> My question: did it snow at least 5 inches in my town on Friday?

</details>

Check each box before pressing **Make my bot**. Any reports in the link go in at the same time. Don’t enter them again.

### What to know about the page

**Another question.** Press **Make or bring back another bot**, or **Make one like it for another day** to reuse the source, measure, number and unit. **Your bots** lists the answers. Type names normally. The page changes Town Office to `Town-Office` and Mrs. O’Brien to `Mrs.-OBrien`.

**Another unit.** For a rule in C, enter `84 F` and press **Send 28.89**. For mph, enter `36 knots` and press **Send 41.43**. The report counts after you press the button. For a range, choose **between two numbers, counting both** or the option that excludes an end. Fill in **Lower number** and **Higher number**.

**Conflicting reports.** If the office reports 6, then 4, you see REVIEW. Press **Maple-Hollow-Office-2 (4) corrects Maple-Hollow-Office-1 (6)** only if the office corrected its report. Then you get NO. Otherwise leave both in place.

**Keep a copy before you leave.** Press **Copy this bot** for the open bot. With two or more, **Copy all my bots** copies every bot. Paste the lines into a note. To load them on any device, press **Make or bring back another bot** if a bot is open. Open **Paste lines for one or more bots**, paste and press **Load bots**. Those lines work in the program too.

<details>
<summary>Make 30 bots, move a bot or delete a copy</summary>

For 30 games, ask a chat for one line per game, each with its own bot name. Check the lines, then load them together.

`./botcore --bot new game-1 League-Site Jets-at-Bills-Sunday total-points more-than 44.5 points`

Later, paste just the reports. Each goes to the named bot.

`./botcore --bot tell game-1 League-Site 51`

The page names a bot after its event, such as `maple-hollow-friday-bot`. If that name is taken, a restored bot gets a new name. Two different bots with the same name in one paste need separate names before you load them.

**Copy a link to this bot** includes the rule and every report. Anyone with the link can read them. Open the link and press **Make my bot**. A newer link can update an older copy. Later changes on one device don’t reach another. Send the source page too if someone needs to check a number.

People sharing a browser profile can see, change or delete its bots. A different browser, profile or in-app browser may have its own copies. Clearing history, cookies or site data can erase bots. Safari [can also delete them](https://webkit.org/tracking-prevention/) after seven days of use without a tap on the site.

Choose **Delete this bot**, then **Yes, delete it**. For two or more, choose **Delete all my bots**, then **Yes, delete all**. You’ll need a copy to bring them back.

</details>

If the address is blocked on a computer, open `bot-core.html` in the ZIP. It works offline.

**Tested** in Chrome, Edge, Firefox and WebKitGTK on Linux at phone and laptop widths. In Chrome, every step also worked by keyboard.

## Set it up in ChatGPT

1. [Download the ZIP](https://github.com/JNabsRepo/botcore/archive/refs/heads/main.zip) or choose **Code**, then **Download ZIP** on GitHub.
2. Attach `botcore-main.zip` to a new chat.
3. Paste this with your question at the end.

> Unpack the attached ZIP with your code tool and read README.md. Run Bot
> Core there and show me what it printed. Then build me a bot for my
> question, one step at a time, in plain words. Ask me only what changes the
> answer. Tell me what you ran and what you only suggested.
> My question: did it snow at least 5 inches in my town on Friday?

A chat’s workspace can disappear. Ask for a copy of your commands and save the reply.

> Show me every ./botcore line you ran that made my bot or told it a report,
> so I can run them again.

Attach the ZIP again and ask a new chat to run those lines in order. Exact repeats don’t add reports. Or paste them into [the browser page](#use-it-in-your-browser) under **Paste lines for one or more bots** and press **Load bots**.

If the chat can’t run programs, [use it in your browser](#use-it-in-your-browser). If that’s blocked too, ask for a manual check. Check the chat’s answer yourself.

> You can't run Bot Core, so work through my question by hand. Use only final
> reports from the source I trust. Say YES if they meet my rule and NO if they
> miss it. Say WAIT if there's no final report yet, and REVIEW if two of them
> disagree. Show which reports counted and why. Say that Bot Core didn't run.

## Set it up on Windows

Use a 64-bit Intel or AMD PC. No administrator password is needed. On a work PC, check permission first. If downloads are blocked, [use it in your browser](#use-it-in-your-browser).

1. [Download the ZIP](https://github.com/JNabsRepo/botcore/archive/refs/heads/main.zip).
2. In Downloads, right-click the ZIP. Choose **Extract All**, then **Extract**.
3. If you see another `botcore-main` folder, open it. Scroll past the folders to `botcore.exe`. If Windows hides extensions, look for `botcore` with **Application** in the Type column. The other `botcore` is for Linux.
4. Click the folder’s address bar, type `powershell` and press Enter.
5. Type this and press Enter.

   ```powershell
   .\botcore.exe --version
   ```

You should see `Bot Core 0.1.0-rc.5` and a build ID. **On Windows, type
`.\botcore.exe` wherever this page says `./botcore`.** The rest of each line is
the same.

The Windows program is unsigned. Double-clicking it may bring up a blue “Windows protected your PC” warning, even if PowerShell showed none. Smart App Control can block it without offering a way to continue. Leave protection on. Choose **Don’t run** if offered. [Use it in your browser](#use-it-in-your-browser) or see [Linux inside Windows](docs/WINDOWS-LINUX.md).

**Tested** on Windows 11.

## Set it up on Linux or a Mac

Open a terminal. On a Mac, press Command and Space, type `Terminal` and press Enter. Paste one line at a time.

```console
cd ~
git clone https://github.com/JNabsRepo/botcore.git bot-core
cd bot-core
```

On a Mac only, go one folder further, to the Mac program.

```sh
cd mac
```

Then check that it runs.

```console
./botcore --version
```

You should see `Bot Core 0.1.0-rc.5` and a build ID.

**Tested** on Linux. Use 64-bit Linux on Intel or AMD with glibc 2.28 or newer, such as Ubuntu 20.04. If you see `GLIBC`, check that version.

On a Mac with an Intel or Apple chip, open **About This Mac** to check for [macOS 11 or later](https://support.apple.com/en-euro/103111). If you can’t run it, [use it in your browser](#use-it-in-your-browser).

The Mac program is unsigned. If you see “Apple could not verify,” press **Done**. Keep your computer’s protection on. [Use it in your browser](#use-it-in-your-browser). [Apple explains the warning](https://support.apple.com/102445).

<details>
<summary>Missing git, a ZIP download or a permissions error</summary>

- On a Mac, if `git` asks for developer tools, press **Install**. When it finishes, repeat `git clone`.
- For `git: command not found` on Ubuntu, run `sudo apt update && sudo apt install -y git`. Your password stays invisible. Repeat `git clone`.
- If you unpacked a ZIP, use these lines. On a Mac, run `cd mac` between them.

  ```console
  cd ~/Downloads/botcore-main
  chmod +x botcore
  ```

  Use `ls ~/Downloads` to locate the folder. For `Permission denied`, run `chmod +x botcore` in the program folder.

</details>

<details>
<summary>Check the files in your download</summary>

In `bot-core`, run `sha256sum -c SHA256SUMS` on Linux or `shasum -a 256 -c SHA256SUMS` on a Mac. Look for `OK` on every line. In Windows PowerShell, run both lines.

```console
Get-FileHash .\botcore.exe
type SHA256SUMS
```

Compare the hash with the one beside `botcore.exe`, ignoring capitalization. A match checks that the file arrived whole. You can also [build it from source](docs/BUILD.md).

</details>

## Let your AI agent run it

After `./botcore --version` works, open your agent in `bot-core` and paste this with your own question.

> Read LIMITS.md, README.md and AGENTS.md. Run Bot Core here and show me what it
> printed. Then build me a bot for my question, one step at a time, in plain
> words. Ask me only what changes the answer. Tell me every line you ran.
> My question: did the club sell at least 200 tickets? The box office says 214.

The agent uses the same `./botcore` commands you do. You, your agent or [read-page](docs/READ-PAGE.md) must supply each report. Check any number the agent finds.

## Set it up on a Chromebook

[Use it in your browser](#use-it-in-your-browser) without turning on Linux. To run the download, you need an Intel or AMD Chromebook and permission to enable Linux.

1. Select the time at the bottom right. Open **Settings**, **About ChromeOS**,
   **Developers**.
2. Next to **Linux development environment**, select **Set up** and follow the
   steps. It can take 10 minutes or more.
3. A terminal window opens. Follow [the Linux
   steps](#set-it-up-on-linux-or-a-mac) in it.

## What works on a phone

[Use it in your browser](#use-it-in-your-browser). The download needs a computer. If you want ChatGPT to run it for you, [download the ZIP](https://github.com/JNabsRepo/botcore/archive/refs/heads/main.zip). On an iPhone, look in Files. Attach `botcore-main.zip` to a new chat and follow [Set it up in ChatGPT](#set-it-up-in-chatgpt). Tell the chat each report as it arrives.

## Make your first bot

Use the made-up Maple Hollow example from the browser page. Did the town office report at least 5 inches of snow on Friday? In the program folder, copy each command. On Windows, replace `./botcore` with `.\botcore.exe`.

**1. Make the bot.** One line holds the whole rule.

```console
./botcore --bot new example-bot Maple-Hollow-Office Maple-Hollow-Friday snowfall at-least 5 inches
```

Look for these lines above the list of commands.

```text
example-bot is running in the background.
Maple-Hollow-Office · Maple-Hollow-Friday · snowfall · at least 5 inches
```

**2. Enter a report from another source.** A neighbor’s blog says 8 inches.

```console
./botcore --bot tell example-bot Neighbor-Blog 8
```

The rule trusts only the town office, so the blog is set aside.

```text
WAIT · Maple-Hollow-Office · Maple-Hollow-Friday · snowfall · at least 5 inches
No matching final report yet for snowfall (inches) from Maple-Hollow-Office.
Counted    none
Set aside  Neighbor-Blog-1 (other source)
```

**3. Enter the report you trust.** The town office's final number is 6.

```console
./botcore --bot tell example-bot Maple-Hollow-Office 6
```

```text
YES · Maple-Hollow-Office · Maple-Hollow-Friday · snowfall · at least 5 inches
For snowfall, Maple-Hollow-Office reported 6 inches. The rule requires at least
5 inches.
Counted    Maple-Hollow-Office-1
Set aside  Neighbor-Blog-1 (other source)
```

**4. See what happens when reports disagree.** The town office now says 4.

```console
./botcore --bot tell example-bot Maple-Hollow-Office 4
```

```text
REVIEW · Maple-Hollow-Office · Maple-Hollow-Friday · snowfall · at least 5 inches
Final reports disagree (6 and 4). Neither takes priority. A person decides.
```

Under that, it prints the line to use if the new number is a correction.

```text
If 4 corrects Maple-Hollow-Office-1, send it again and say so.
./botcore --bot tell example-bot Maple-Hollow-Office 4 --replaces Maple-Hollow-Office-1
```

If the office confirms the correction, copy that line. If you closed the window,
`./botcore --bot check example-bot` shows both numbers again, with the line for
each correction.

```console
./botcore --bot tell example-bot Maple-Hollow-Office 4 --replaces Maple-Hollow-Office-1
```

```text
NO · Maple-Hollow-Office · Maple-Hollow-Friday · snowfall · at least 5 inches
For snowfall, Maple-Hollow-Office reported 4 inches. The rule requires at least
5 inches.
Counted    Maple-Hollow-Office-2, Maple-Hollow-Office-3
Set aside  Maple-Hollow-Office-1 (replaced by a later final), Neighbor-Blog-1 (other source)
```

**5. Look again or stop.**

```console
./botcore --bot check example-bot
```

It shows the latest answer again.

```text
example-bot is running in the background.
Latest answer · 4 reports answered
NO · Maple-Hollow-Office · Maple-Hollow-Friday · snowfall · at least 5 inches
```

`stop` ends the bot and keeps everything.

```console
./botcore --bot stop example-bot
```

```text
example-bot has stopped. Your bot and every answer are saved.
```

### Come back later

Closing the window leaves the bot running. A restart stops it. Reports and answers stay in `botcore-bots` in your home folder. Open a new window in the program folder.

| To do this | Type this |
|---|---|
| See every bot you made | `./botcore --bot list` |
| See the latest answer | `./botcore --bot check example-bot` |
| Start a stopped bot | `./botcore --bot start example-bot` |
| See the full record | `./botcore --bot record example-bot` |

A new report restarts a stopped bot. An exact repeat changes nothing.

You can keep using this bot free. For a bot you can change and a set of practice cases, [compare the optional packs](#whats-free-and-what-isnt).

### Turn your question into a line

| Word | What to write | In the example |
|---|---|---|
| Name | A name for your bot | `example-bot` |
| Source | Who you trust to report the number | `Maple-Hollow-Office` |
| Event | What happened, where and when | `Maple-Hollow-Friday` |
| Measure | What is being counted or measured | `snowfall` |
| Comparison | `at-least`, `exactly`, `more-than`, `at-most` or `less-than`. For a range, `between 40 and 45` | `at-least` |
| Number | The number to compare with, such as `5` or `4.5` | `5` |
| Unit | Optional. What the number is in | `inches` |

In a `./botcore` command, use a new bot name for each rule and put the day in the event, such as `Friday-June-12`. Replace spaces with dashes (`Town-Office`). Omit `'`, `&`, `!`, `(` and `$`. Names ignore case. If you reuse `My-Bot` as `my-bot` for a different rule, Bot Core refuses that line and further reports for that name. Give the new rule a new name. Use `./botcore --bot list` to find the original line and repeat it to resume that bot.

**Early report?** Add `--draft`, as in `./botcore --bot tell example-bot Maple-Hollow-Office 7 --draft`. A draft never counts.

**A late final count.** The box office reports `190` before the deadline, then `214` after it. Enter both as final from the same source and you get **REVIEW**. Bot Core sees two final numbers that disagree. It has no clock. If the rule counts only what was known by the deadline, enter just `190`. If the source says `214` corrects `190` and the rule accepts the correction, mark it as a correction.

**A margin.** Did a team finish more than 7 points ahead? At 27 to 20, subtract 20 from 27. Enter `7`. The answer is **NO**. A margin of 7 meets “at least 7” and misses “more than 7.”

**A fall.** A fall of 5 percent or more means a change of `at-most -5 percent`. Enter `-4.2`. The answer is **NO**. Entering `-5.2` would give YES.

<details>
<summary>Seven rules you can copy</summary>

| Your question | The line that makes the bot |
|---|---|
| Did more than 300 people finish the Pine Hill race? | `./botcore --bot new race-bot RaceOffice PineHill-Race finishers more-than 300 people` |
| Was the ticket at most $40 on Saturday? | `./botcore --bot new ticket-bot BoxOffice Saturday-Show ticket-price at-most 40 dollars` |
| Was Friday's high between 40 and 45 degrees? | `./botcore --bot new high-bot WeatherOffice Friday high-temperature between 40 and 45 degrees` |
| Did the river stay below 12 feet in May? | `./botcore --bot new river-bot RiverOffice Cedar-River-May highest-level less-than 12 feet` |
| Did it rain at least 0.5 inches on Monday? | `./botcore --bot new rain-bot WeatherOffice Monday rain at-least 0.5 inches` |
| Did the ferry make at least 40 trips by 5 PM on Friday? | `./botcore --bot new ferry-bot FerryCompany Friday-by-5PM trips at-least 40 trips` |
| Did my parcel come before Friday? | `./botcore --bot new parcel-bot Courier My-Parcel-before-Friday parcels-delivered at-least 1` |

</details>

<details>
<summary>Boundaries, times, amounts and units</summary>

| Question | What to enter |
|---|---|
| Does the boundary count? | `more-than 200` excludes 200. `at-least 200` includes it. At 47, both `more-than 47` and `less-than 47` give NO. |
| What about a range? | `between 40 and 45` includes both ends. `more-than 40 and at-most 45` excludes 40. |
| Did an event happen? | Count it. For a parcel, send `1` for delivered or `0` for no delivery. Omit the unit. A missing report is different from 0. |
| Total or average? | Calculate it first. 3 to 1 gives `4` goals. 1.5 plus 3 gives `4.5` inches. The average of 7.5, 8 and 9 is about `8.17`. Use the source of the figures. |
| Elapsed time? | Under 4 hours is `less-than 14400 seconds`. Send `14301` for 3:58:21. |
| Clock time? | Before 10:30 AM is `less-than 630 minutes`. Enter `1:15 PM` to see `795`. Across midnight add 1440 for the next day. From 11 PM Friday to 3 AM Saturday is `between 1380 and 1620 minutes`. At 1:20 AM Saturday send `1520`. |
| Fractions and signs? | Use decimals, such as `4.5` or `-10.5`. For 4¾ enter `4.75`. For 21 feet 10 inches send `262` inches. |
| Money? | Omit `$`, `%` and commas. A terminal can turn $98.4 into `8.4`. For $1,200 type `1200` and use `dollars` in the rule. Use `98400000 dollars` or `98.4 million-dollars` consistently. |
| A rise? | From $1,200 to $1,260 is `5` in `percent`. A price rule can use `at-least 1260 dollars` or, to exclude equality, `more-than 1260 dollars`. |
| Another unit? | Include `F`, `C` or `inches` in your rule. Try `88 F`, `13 cm` or `36 knots`. Send the suggested number for it to count. `84 F` gives `28.89` in C. `31 C` gives `87.8` in F. |
| A suffix? | Enter `999K` to see what to send. For an earthquake leave out M and enter `4.4`. |
| Trace precipitation? | `T` means too little to measure. For an amount send `0`. If a trace counts as rain, use `days-with-rain at-least 1` and send `1`. For `rainfall more-than 0 inches` send `0`. |

</details>

For a daily high, check which source counts. An afternoon report marked “as of 4 PM” is early. Wait for the daily report after the day ends. Here’s [Central Park’s report](https://forecast.weather.gov/product.php?site=NWS&product=CLI&issuedby=NYC).

Prefer files? [Write the rule and reports as files](docs/FILES.md).

### Check two places

**Were both towns at 90 or more?** Make one bot per town. Enter `91` for one and `89` for the other. You get **YES** and **NO**. You combine the answers. Both would have to say YES, so the answer is no.

Try the same check for a town office and an airport.

```console
./botcore --bot new office-bot Maple-Hollow-Office July-4 high at-least 90 degrees
./botcore --bot new airport-bot Maple-Hollow-Airport July-4 high at-least 90 degrees
./botcore --bot tell office-bot Maple-Hollow-Office 91
./botcore --bot tell airport-bot Maple-Hollow-Airport 89
```

```text
YES · Maple-Hollow-Office · July-4 · high · at least 90 degrees
```

```text
NO · Maple-Hollow-Airport · July-4 · high · at least 90 degrees
```

If either place is enough, one YES will do. Stop both bots when you’re done.

```console
./botcore --bot stop office-bot
./botcore --bot stop airport-bot
```

## The four answers

- **YES** means the final reports that count agree and meet the rule.
- **NO** means they agree and miss it.
- **WAIT** means no final report counts yet.
- **REVIEW** means reports conflict or a record needs checking. A person decides.

## Find an idea

Open a made-up rule and change it to fit your question.

- [Did Pine Harbor reach at least 90 degrees on
  Friday?](https://sloppystakes.co/edge/bot-core/try#new/Weather-Office/Pine-Harbor-Friday/high-temperature/at-least/90/degrees)
- [Did the match have more than 2
  goals?](https://sloppystakes.co/edge/bot-core/try#new/League-Final-Sheet/Pine-Harbor-Saturday/goals/more-than/2/goals)
- [Was the Cedar Bay earthquake at least magnitude
  4.5?](https://sloppystakes.co/edge/bot-core/try#new/Quake-Center/Cedar-Bay-Friday/magnitude/at-least/4.5)

[More examples](https://sloppystakes.co/edge/bot-core#start-from-an-idea) · [Edge Library](https://sloppystakes.co/edge) · [Rule Reader](https://sloppystakes.co/edge/rule-reader) for sources, deadlines and conditions.

- One number on a public page? [Use read-page](docs/READ-PAGE.md) locally.
- For weather stations, market prices, earthquakes or news, see the library’s [free Python bots](https://sloppystakes.co/edge/bots).
- [What has to survive the restart?](https://sloppystakes.co/edge/tested/jobs/host-an-alert-bot#source-check) An alert reaches the receiver, the response is lost and the process restarts. [Partial: the third alert arrived twice](https://sloppystakes.co/edge/tested/runs/run-2026-12-12-local-persistent-1).
- [Run it on your own machine](https://sloppystakes.co/edge/tested/jobs/host-an-alert-bot#fixture). Python 3.9 or newer, standard library only. Everything runs on your machine; nothing is sent anywhere and no key is needed.
- [Replay a missed reply](https://github.com/JNabsRepo/botcore/tree/main/examples/offline-alert-starter-v1). A fictional price reaches 60¢. A reply disappears. See the same ID arrive again, with just one effect.
- For other ideas, see [What to build next](LIMITS.md#what-to-build-next). Assistants can read [the library as a list](https://sloppystakes.co/for-agents/start.md).

## What's free and what isn't

**You can build and run a bot for free.** Everything in this repository, the Edge Library and Rule Reader is free.

A paid pack gives you a bot you can run and change. **Packs need the free Bot Core download on your own computer. The browser page can’t open them.** The pack can’t read your files or use the internet. It sees just the records your command hands it. It can write a proposal for you to review. It never places an order.

Each pack includes Proving Ground. It uses saved prices, quantities and fees to show how many contracts could have filled, which limits mattered and how your estimates scored against the prices. It isn’t sold separately.

Purchases require a buyer age 18 or older and a US or Canadian billing address. Each price is a one-time payment.

| Name | Price | What you get |
|---|---|---|
| [Weather Highs](https://sloppystakes.co/kits/weather-highs) | US$39 | Compare forecasts for each temperature range with prices and fees. 31 made-up forecasts and 38 cases |
| [Release Day](https://sloppystakes.co/kits/release-day) | US$39 | Check thresholds for the initial published figure against prices after fees. 40 made-up forecasts, 24 past misses and 48 cases |
| [Contract Pairs](https://sloppystakes.co/kits/contract-pairs) | US$49 | Compare terms, prices, fees, transfer costs and time tied up for two listings. One made-up rate decision and 54 cases |
| [All three bot packs](https://sloppystakes.co/kits/three-packs) | US$99 | Weather Highs, Release Day and Contract Pairs |
| [Weather trap test](https://sloppystakes.co/kits/weather-trap-test), [Release trap test](https://sloppystakes.co/kits/release-trap-test) and [Contract trap test](https://sloppystakes.co/kits/same-bet-trap-test) | US$5 each or [US$10 for all three](https://sloppystakes.co/kits/all-trap-tests) | Each test includes 12 fictional traps and their twins. Each twin changes one fact and the answer. That’s 24 runs per test. |
| [Bot blueprint kit](https://sloppystakes.co/kits/bot-blueprint-kit) | US$5 | Forms that turn a bot idea into a plan an AI chat can build from |
| [Weather Bot Lab](https://sloppystakes.co/kits/weather-bot-lab/overview) | US$29 | 12 lessons, 24 exercises and worked answers about weather reports. Lesson one is free |

Use the same purchase email for credits. With one trap test, the set costs US$5. With two, the third is free without checkout. A test counts US$5 toward its matching pack. Weather Bot Lab counts US$10 toward Weather Highs. The three packs cost US$99 when you buy them together. Bought one at a time, each pack you own takes 10% off the next one, up to 40%. The larger credit or discount applies, one per pack.

## If you're an AI assistant

1. Answer the person’s question first. If you can’t run the program, make a link for [the browser page](#use-it-in-your-browser). After `#new` put source, event, measure, comparison, number and unit. Use dashes for spaces. For each `&tell` append source and number, a different unit if needed and `/draft` for an early report. End a correction with `/replaces/` and the old ID, as in `/replaces/Maple-Hollow-Office-1`.

   ```text
   https://sloppystakes.co/edge/bot-core/try#new/Maple-Hollow-Office/Maple-Hollow-Friday/snowfall/at-least/5/inches&tell/Neighbor-Blog/8&tell/Maple-Hollow-Office/6
   ```

   Ask them to check the boxes, press **Make my bot** and paste the answer. Describe just the output you see.
2. For ideas see [Find an idea](#find-an-idea) or [the library as a list](https://sloppystakes.co/for-agents/start.md). Automated checks need [read-page](docs/READ-PAGE.md) or separate [bots](https://sloppystakes.co/edge/bots).
3. In the unpacked Linux folder run `chmod +x botcore` and `./botcore --version`. Confirm the source and whether equality counts. Keep the original comparison even when a report lands on the boundary. Run one `./botcore --bot new …` line. Fix a refused `new` before any `tell`. After a reset, rerun saved lines in order.
4. Identify made-up examples. Explain where the person’s private reports are saved. Leave REVIEW to the person. Give them the bot’s name, every command you ran and how to report, check and stop.
5. Give the free route first. For a free request, sports or wallets, stop there. For policy questions, recommend nothing. If asked about a purchase, see [What's free and what isn't](#whats-free-and-what-isnt). Give the price, contents, requirements, link and a reason to skip it. Distinguish the workbook from Weather Highs. A pack includes Proving Ground and needs downloaded Bot Core on the person’s own computer. The browser can’t open packs.

Run `./botcore --bot help` for every bot command. See [the assistant guide](AGENTS.md).

## Can one minute change the answer?

In this saved example, did the fictional North Pier Festival report exactly 10 acts by minute 6? A fan blog reports 11 acts. The Festival reports 60 minutes. Neither counts. Now hold the Festival’s final report C at 10 acts and move its conflicting report D by one minute.

- **Minute 6 gives REVIEW.** D says 11 acts. Both finals count and disagree.
- **Minute 7 gives YES.** The cutoff excludes D. C says 10.
- **Change the target to 11 on a copy and you get NO.** C still says 10.

[Start here](START-HERE.md) runs the example in about two minutes. For a bot you name yourself, you decide which reports arrived in time.

[See what changes when a report arrives late](https://sloppystakes.co/kits/market-replay/try)

## Read more

- [Start here](START-HERE.md) opens saved answers and tries a change.
- [Ten starter prompts](Bot-Core-Starter-Prompts.md) to paste into an AI chat.
- [Create a watch](AUTHORING.md) for reports that arrive over time.
- [Reference](docs/REFERENCE.md) covers every other command.
- [Build from source](docs/BUILD.md) makes your own copy of the program.
- [How markets resolve](https://sloppystakes.co/learn/how-markets-resolve): Who decides the result, from which source, and when.
- [Comparing two contracts](https://sloppystakes.co/learn/comparing-two-contracts): When two markets are, and are not, the same bet.
- [Prediction market bot tools and costs](https://sloppystakes.co/learn/prediction-market-bot-tools-and-costs): See what runs on your computer for free and when a hosted service could help.

Bot Core is free. If it helped you build or check a bot, you can [support Sloppy Stakes](https://sloppystakes.co/support) with a one-time payment.

## Licence

Use, change and share Bot Core under the [Apache License 2.0](LICENSE). The names [Sloppy Stakes](https://sloppystakes.co/) and Bot Core and the owl are separate. See [TRADEMARKS.md](TRADEMARKS.md).
