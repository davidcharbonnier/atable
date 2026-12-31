-- Where an item is bought, its category and the "in basket" mark, each with its own history.
ALTER TABLE items ADD COLUMN place TEXT; -- JSON {"store", "except", "once"}; NULL is anywhere
ALTER TABLE items ADD COLUMN place_rev INTEGER NOT NULL DEFAULT 0;
ALTER TABLE items ADD COLUMN place_by TEXT NOT NULL DEFAULT '';
ALTER TABLE items ADD COLUMN category TEXT;
ALTER TABLE items ADD COLUMN category_rev INTEGER NOT NULL DEFAULT 0;
ALTER TABLE items ADD COLUMN category_by TEXT NOT NULL DEFAULT '';
ALTER TABLE items ADD COLUMN in_basket INTEGER NOT NULL DEFAULT 0;
ALTER TABLE items ADD COLUMN basket_rev INTEGER NOT NULL DEFAULT 0;
ALTER TABLE items ADD COLUMN basket_by TEXT NOT NULL DEFAULT '';

-- The catalog: stores, categories and products. Edited online only; `rev` sends changes to phones.
CREATE TABLE stores (
    id             TEXT PRIMARY KEY,
    name           TEXT NOT NULL,
    category_order TEXT NOT NULL DEFAULT '[]', -- JSON category IDs
    schedule       TEXT, -- JSON {"deadline", "delivery"}
    once           TEXT, -- JSON {"week", "deadline", "delivery"}
    archived       INTEGER NOT NULL DEFAULT 0,
    rev            INTEGER NOT NULL
);

CREATE TABLE categories (
    id       TEXT PRIMARY KEY,
    name     TEXT, -- NULL: a starting category, which the app names in its own language
    position INTEGER NOT NULL,
    deleted  INTEGER NOT NULL DEFAULT 0,
    rev      INTEGER NOT NULL
);

INSERT INTO categories (id, position, rev) VALUES
    ('produce', 0, 0), ('bakery', 1, 0), ('meat', 2, 0), ('dairy', 3, 0), ('frozen', 4, 0),
    ('pantry', 5, 0), ('cans', 6, 0), ('condiments', 7, 0), ('snacks', 8, 0), ('drinks', 9, 0),
    ('personal', 10, 0), ('household', 11, 0);

-- What is remembered about a name: its usual store and category, and how often it is bought.
CREATE TABLE products (
    id        TEXT PRIMARY KEY,
    name      TEXT NOT NULL,
    aliases   TEXT NOT NULL DEFAULT '[]', -- JSON names that mean this product
    place     TEXT,
    category  TEXT,
    purchases INTEGER NOT NULL DEFAULT 0,
    bought_on TEXT, -- at most one purchase is counted per day
    deleted   INTEGER NOT NULL DEFAULT 0,
    rev       INTEGER NOT NULL
);

INSERT INTO products (id, name, rev)
    SELECT lower(hex(randomblob(16))), trim(name), 0 FROM items
    WHERE deleted_by IS NULL GROUP BY lower(trim(name));
