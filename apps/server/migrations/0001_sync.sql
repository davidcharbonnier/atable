-- Every accepted change takes the next revision. Phone clocks are never stored.
-- The random token tells two histories apart: after a restore, revision numbers are reused.
CREATE TABLE revisions (rev INTEGER PRIMARY KEY, token TEXT NOT NULL);

-- Each field remembers which revision and device last changed it.
CREATE TABLE items (
    id         TEXT PRIMARY KEY,
    name       TEXT NOT NULL,
    name_rev   INTEGER NOT NULL,
    name_by    TEXT NOT NULL,
    quantity   TEXT, -- JSON {"amount", "unit"}
    qty_rev    INTEGER NOT NULL,
    qty_by     TEXT NOT NULL,
    checked    INTEGER NOT NULL,
    check_rev  INTEGER NOT NULL,
    check_by   TEXT NOT NULL,
    deleted_by TEXT, -- NULL while the item is on the list
    created_rev INTEGER NOT NULL,
    rev        INTEGER NOT NULL
);

-- Last revision at which a device added or edited an item: a delete must not discard unseen work.
-- `added_rev` is its last add (first or again), 0 if none: a purchase made without seeing it is
-- reported to that device.
CREATE TABLE touches (
    item_id TEXT NOT NULL,
    device  TEXT NOT NULL,
    rev     INTEGER NOT NULL,
    added_rev INTEGER NOT NULL,
    PRIMARY KEY (item_id, device)
);

-- Items added more than once: later changes to `alias` apply to `item_id`.
CREATE TABLE aliases (
    alias   TEXT PRIMARY KEY,
    item_id TEXT NOT NULL,
    rev     INTEGER NOT NULL
);

-- Others who deleted an already deleted item without knowing: told too if it comes back.
CREATE TABLE deleters (
    item_id TEXT NOT NULL,
    device  TEXT NOT NULL,
    PRIMARY KEY (item_id, device)
);

-- Makes resending harmless.
CREATE TABLE applied_ops (id TEXT PRIMARY KEY);

-- Home Assistant users who have logged in.
CREATE TABLE users (
    id       TEXT PRIMARY KEY, -- the HA user ID
    name     TEXT NOT NULL,
    is_admin INTEGER NOT NULL
);

-- One per logged-in phone. Signing out keeps the row: past changes still belong to someone.
CREATE TABLE devices (
    id         TEXT PRIMARY KEY,
    user_id    TEXT NOT NULL REFERENCES users (id),
    name       TEXT NOT NULL,
    token_hash TEXT NOT NULL UNIQUE,
    revoked    INTEGER NOT NULL DEFAULT 0
);

-- Open choices, seen on all of a person's phones. One per item, person and kind, so a chain of
-- offline edits gives one notice.
CREATE TABLE conflicts (
    id      INTEGER PRIMARY KEY AUTOINCREMENT,
    item_id TEXT NOT NULL,
    user_id TEXT NOT NULL,
    kind    TEXT NOT NULL, -- name | quantity | checked | delete | bought_quantity
    theirs  TEXT NOT NULL, -- JSON: the value this person wanted, or for bought_quantity the new one
    UNIQUE (item_id, user_id, kind)
);
