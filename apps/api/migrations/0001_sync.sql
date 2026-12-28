-- Every accepted change takes the next revision. Phone clocks are never stored.
CREATE TABLE revision (value INTEGER NOT NULL);
INSERT INTO revision VALUES (0);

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
    created_by TEXT NOT NULL,
    created_rev INTEGER NOT NULL,
    rev        INTEGER NOT NULL
);

-- Last revision at which a device added or edited an item: a delete must not discard unseen work.
CREATE TABLE touches (
    item_id TEXT NOT NULL,
    device  TEXT NOT NULL,
    rev     INTEGER NOT NULL,
    PRIMARY KEY (item_id, device)
);

-- Items added more than once: later changes to `alias` apply to `item_id`.
CREATE TABLE aliases (
    alias   TEXT PRIMARY KEY,
    item_id TEXT NOT NULL,
    rev     INTEGER NOT NULL
);

-- Makes resending harmless.
CREATE TABLE applied_ops (id TEXT PRIMARY KEY);

-- Open choices. TODO(login): key them by person (HA user), not device.
-- One per item, device and kind, so a chain of offline edits gives one notice.
CREATE TABLE conflicts (
    id      INTEGER PRIMARY KEY AUTOINCREMENT,
    item_id TEXT NOT NULL,
    device  TEXT NOT NULL,
    kind    TEXT NOT NULL, -- name | quantity | checked | delete | bought_quantity
    theirs  TEXT NOT NULL, -- JSON: the value this device wanted, or for bought_quantity the new one
    UNIQUE (item_id, device, kind)
);
