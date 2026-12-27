"""Sloppy Stakes offline starter. MIT. Fictional integer-cent quotes only."""
import json
from pathlib import Path
import sqlite3
import sys

OUT = Path(__file__).resolve().parent / "out"


def arm(db, tick, threshold, max_age):
    if tick.get("disconnect"):
        return "disconnected"
    price = tick["price_cents"]
    age = tick["read_s"] - tick["quoted_s"]
    if age < 0 or age > max_age:
        return "stale"
    if type(price) != int or not 0 <= price <= 100:
        return "invalid"
    if price < threshold:
        db.execute("UPDATE sender SET high=0, pending=NULL")
        return "below"
    high, pending, seq = db.execute("SELECT * FROM sender").fetchone()
    if high and not pending:
        return "still_high"
    if not pending:
        pending = "event-" + str(seq + 1)
        db.execute("UPDATE sender SET high=1, pending=?, seq=seq+1", (pending,))
    return pending


def receive(path, event):
    """One committed row is the entire local effect, including after restart."""
    db = sqlite3.connect(path)
    try:
        with db:
            db.execute("CREATE TABLE IF NOT EXISTS inbox(id TEXT PRIMARY KEY)")
            written = db.execute("INSERT OR IGNORE INTO inbox VALUES(?)", (event,)).rowcount
        return "applied" if written else "repeat_ignored"
    finally:
        db.close()


def run(config):
    OUT.mkdir(exist_ok=True)
    sender, receiver, inbox = OUT / "sender.db", OUT / "receiver.db", OUT / "inbox.json"
    # Every run starts with empty records. They stay in out/ when it ends.
    for old in (sender, receiver, inbox):
        for path in (old, Path(str(old) + "-journal")):
            if path.exists():
                path.unlink()
    trace = []
    for tick in config["ticks"]:
        # Reopening on each check models a new process with the same disk.
        db = sqlite3.connect(sender)
        try:
            with db:
                db.execute("CREATE TABLE IF NOT EXISTS sender(high INTEGER, pending TEXT, seq INTEGER)")
                if not db.execute("SELECT 1 FROM sender").fetchone():
                    db.execute("INSERT INTO sender VALUES(0, NULL, 0)")
                step = arm(db, tick, config["threshold_cents"], config["max_age_s"])
            if step.startswith("event-"):
                outcome = receive(receiver, step)
                trace.append([step, outcome])
                if tick.get("lose_reply"):
                    continue
                with db:
                    db.execute("UPDATE sender SET pending=NULL")
            else:
                trace.append([None, step])
        finally:
            db.close()
    save(receiver, inbox)
    return trace


def save(receiver, inbox):
    """The receiver's rows as text, read back from its database."""
    db = sqlite3.connect(receiver)
    try:
        rows = [row[0] for row in db.execute("SELECT id FROM inbox ORDER BY rowid")]
    finally:
        db.close()
    inbox.write_text(json.dumps(rows, indent=2) + "\n", encoding="utf-8")
    # Not on standard output, which --show keeps as plain JSON.
    print("wrote", inbox, file=sys.stderr)


if __name__ == "__main__":
    from verify import check
    check(run)
