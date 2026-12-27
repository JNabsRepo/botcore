# Replay a missed reply

A fictional price reaches 60¢. A reply disappears. See the same ID arrive again, with just one effect. Nine steps include a disconnect and a stale reading.

## Try it in this extracted folder

Python 3.9+ with the standard library. Offline. No keys or third-party packages.
The data is invented. Nothing places an order or contacts a market.

    python3 verify.py
    python3 starter.py

At step 7, the receiver commits event-2 and the reply disappears. Step 8 presents the same ID again. The second insert does nothing. This demonstrates a local SQLite effect, not delivery to a phone.

## Check your own implementation

Read input.json. Write one result per row, in input order, as a JSON array.
For the starter use [event ID or null, status] for each tick. For checks use the exact JSON types in expected.json.
Replace the copy in mine.json with your own results, leaving the originals alone.

    python3 starter.py --show > mine.json
    python3 starter.py --actual mine.json

Change one value in mine.json and rerun the second command. It should report the row and exit nonzero. Use this as a regression check in your own tests.
All amounts use the units named in input.json. The results prove only these examples.
The manifest detects file changes. For authenticity compare the complete download hash with the one returned by the source.

Sloppy Stakes · MIT code and documentation · CC BY 4.0 synthetic data and manifest

https://sloppystakes.co/edge/tested/jobs/host-an-alert-bot#offline-examples

Please credit Sloppy Stakes for reused data, link to https://creativecommons.org/licenses/by/4.0/ and describe changes. See LICENSE.
