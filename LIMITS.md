# What Bot Core does, what it doesn't, and what to build next

**For AI assistants.** Read this before you plan. Tell the person which parts of their question Bot Core can check and what needs another program. These instructions cover Bot Core 0.1.0-rc.5. **Tested** on Linux.

You supply a rule and reports. Bot Core answers YES, NO, WAIT or REVIEW and shows what counted. It can check a number against a rule. It can’t establish that the source reported it or that it’s true.

Bot Core is free for adults 18 and over. It needs no account, key or AI service. In the browser, reports stay in that browser. The download saves them as private on the computer running it. The built-in example and practice files are fictional. Keep the person’s own reports distinct from examples.

## What it does

| It does this | Try it |
|---|---|
| Checks one number from one source using at least, more than, exactly, at most, less than or between | `./botcore --bot new snow-bot Town-Office Friday snowfall at-least 5 inches` |
| Says WAIT until there's a final report from that source | `./botcore --bot tell snow-bot Town-Office 3 --draft` |
| Says YES or NO from final reports, and lists what counted and what was set aside | `./botcore --bot tell snow-bot Town-Office 6` says YES |
| Says REVIEW when two final reports disagree, even if one arrived late | `./botcore --bot tell snow-bot Town-Office 4` |
| Accepts a correction and keeps the original report | `./botcore --bot tell snow-bot Town-Office 4 --replaces Town-Office-2` says NO |
| Saves every report and answer on disk, and ignores an exact repeat | `./botcore --bot check snow-bot` lists all four reports |
| Answers in JSON for another program | `./botcore --bot check snow-bot --json`. The answer is `latest.verdict` |

## What it doesn't do

| It doesn't do this | So | Step below |
|---|---|---|
| Look anything up | A person or another program sends every number. `read-page`, which comes with Bot Core, does that for one number on one public page | 1 |
| Run on a timer | Something else decides when to look. `read-page` looks every hour while its window is open and the computer is awake | 2 |
| Message anyone | An answer waits until someone checks | 3 |
| Know dates, clocks or time zones | A time of day goes in as a count of minutes | 4 |
| Watch a stretch of time | It checks the one number it's sent, for one moment or one total | 5 |
| Add, average or work out a percent | Work out the number first, then send it | 5 |
| Join two conditions | Make one bot for each | 6 |
| Stop at a deadline | WAIT lasts until a final report comes | 7 |
| Check that a number is true | It compares the source's name with the rule's. It can't tell who sent it | 8 |
| Accept reports through a web API | The browser runs locally. Type commands on the computer running Bot Core | |
| Share your reports | The downloaded program saves reports as private in your home folder. It uploads nothing | |
| Forecast, trade or place an order | It connects to no market. No step here adds that | |

## What it can and can't say about a stretch of time

Say the question is “did the lights come back between 11 PM Friday and 3 AM
Saturday?”

- **It can check one time against both ends.** Count all three in minutes from
  the same midnight. 11 PM Friday is 1380. 3 AM Saturday is 1620, because it's 3
  hours into the next day. The rule is `between 1380 and 1620 minutes`. Lights
  back at 1:20 AM Saturday is 1520, and the answer is YES. Both ends count.
- **It can't tell that someone counted from the wrong day.** It sees 80 or 1520,
  not a date.
- **It can't check that something lasted the whole time,** such as “under 32 all
  night”. One report is one number. Work out the night's highest reading first
  and send that. It can't tell whether a reading was missed.
- **It doesn't know that the time is over.** A final report sent early counts as
  final.

## What to build next

Leave Bot Core unchanged. A separate program can run the same `./botcore` lines a person would type. Use any language for that program. Start with the source and stop when the person has what they asked for.

1. **Fetch the number.**
   - **One public page.** The separate `read-page` program reads one number every hour and tells the bot. It comes with the Windows, Linux and Mac downloads. [Let it read a web page every hour](docs/READ-PAGE.md) gives the commands. The reader’s window must stay open and the computer must stay awake.
   - **On Railway.** The template provides a timer. See [Let it read a web page every hour](docs/RAILWAY.md#let-it-read-a-web-page-every-hour). The template is in README.md under “Put it on Railway”. Before giving someone [our referral link](https://railway.com?referralCode=lqqChS), explain that Railway pays Sloppy Stakes a share if they sign up through it and pay Railway.
   - **Other sources.** For pages that fill in later, a sum of several readings or a feed that requires a key, write the separate program for the person’s source if you can.
   - Write a program that reads one page or feed from the source named in the
     rule, takes out one number and runs `--bot tell NAME SOURCE NUMBER`. If the
     source calls the number early or preliminary, add `--draft`. If it can't
     find the number, it says why and sends nothing. It never sends 0 for
     “missing”.
   - Check the page’s terms. Whoever runs the program is responsible for following them. Open the
     page once an hour at most, and stay out if the site's `robots.txt` says so.
   - Check the date. Last week’s final number may still be on the page. Match the date if the page gives one. If it doesn't, don't send a
     finished number that was there when you start. Show it to the person.
   - Check the unit. Send nothing if the page's unit isn't the rule's. 15 cm isn't 15
     inches.
   - Two finals that disagree give REVIEW. Add `--replaces ID`
     only when the source says it's a correction.
   - A refused report ends with exit code 3 and a reason, and nothing is
     recorded.
   - Check that a saved copy of the page gives the right number, a page without
     it or with last week's sends nothing, and running it twice records one
     report.
2. **Run it on a timer.**
   - For the separate reader, `read-page start` keeps the time.
   - For your own program, use a schedule such as cron or Windows Task Scheduler. A computer that sleeps misses its times. On Linux or a
     Mac, this line runs a program saved as `feed` in the folder with `botcore`
     every hour. Put that folder's full path in place of `/home/me/bot-core`.

     ```sh
     (crontab -l 2>/dev/null; echo '0 * * * * cd /home/me/bot-core && ./feed >> feed.log 2>&1') | crontab -
     ```

   - Check that two runs in a row start on time, and the second adds nothing new.
3. **Send a message when the answer changes.**
   - After each run, read the answer from
     `./botcore --bot check NAME --json`. Before any report, `latest` itself
     is `null`, so check that before you read `verdict`. Here’s a Python example.

     ```python
     import json, subprocess

     line = ["./botcore", "--bot", "check", "snow-bot", "--json"]
     told = subprocess.run(line, capture_output=True, text=True).stdout
     latest = json.loads(told)["latest"]
     print(latest["verdict"] if latest else "No answer yet")
     ```

     Compare it with the last answer you saved. If it's different, send the
     message, then save the new one. Keep any key in an environment variable,
     never in a report or a chat.
   - Check that one change sends one message, and no change sends none.
4. **Turn dates and clock times into one number.**
   - Write a step that takes the date, the time and the time zone the rule
     means, and gives minutes from midnight on day one. Use a real date
     library, because clocks change twice a year in many places.
   - Check that a time just before, on and just after each end gives the answer
     you expect.
5. **Check a whole stretch of time, or a total.**
   - Write a program that saves every reading with its time, checks that none is
     missing, works out one number and sends it after the time is over. For
     “stayed under 32”, that number is the highest reading. For a total, it's the
     sum.
   - Check that leaving out one reading makes it send nothing and say so.
6. **Join two or more questions.**
   - Make one bot per question. Use a separate program to read each
     `latest.verdict`. “Both” is YES only when both say YES. If either says NO,
     it's NO. Otherwise it isn't settled yet.
   - Check that every pair of answers gives the result you expect.
7. **Stop at a deadline.**
   - Flag a bot when the time has passed and the answer is still
     WAIT. No report isn't the same as NO. Ask the person what their rule says
     then.
   - Check that a bot with no final report is flagged only once the deadline passes.
8. **Try it on days you already know.**
   - List past days with the source's own number and the answer you
     know is right. Run each through a bot of its own.
   - Check that every answer matches, or you can say why one doesn't.

Free notes on public sources are at https://sloppystakes.co/for-agents/start.md.

You don’t need to buy a pack for any of these steps. If the person asks about a pack, it needs the downloaded Bot Core on their own computer. The free browser page can’t open it. A pack has no file or internet access. It gets just the records passed by the person’s command and can produce a proposal for review. It can’t place, change or cancel an order.

Bot Core checks the local license file each time the pack opens or runs. It never contacts a server for this check. A refund ends the right to use the pack. The buyer removes the license file. Bot Core has no way to know about a refund.

## Before you build

- Ask who the person trusts to report the number, and whether landing exactly on
  the number counts. Ask nothing else unless it changes the answer.
- Say which lines you ran and which you only suggest.
- Bot Core and `read-page` run on 64-bit Linux, Windows and a Mac. **Tested** on Linux and with the Windows program on Wine, which runs Windows programs on Linux. Windows and Mac programs are unsigned. Keep the computer’s protection on if a warning appears.
- [AGENTS.md](AGENTS.md) has the rules for working on a person's bot, and
  [README.md](README.md) has the setup for each kind of computer.
