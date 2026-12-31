//! The only owner of the list. A device sends its queued changes and gets back everything that
//! changed since the revision it last saw. The conflict rules are in `docs/PLAN.md`, "Sync".

use serde::{Deserialize, Serialize};
use sqlx::{Row, SqliteConnection, SqlitePool, sqlite::SqliteRow};
use utoipa::ToSchema;

use crate::catalog::{self, Category, Product, Store};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct Quantity {
    pub amount: f64,
    pub unit: Option<String>,
}

/// Where an item is bought: at `store`, or anywhere but `except`, or just anywhere.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct Place {
    pub store: Option<String>,
    pub except: Option<String>,
    /// For this purchase only ("need it sooner"): not remembered as the product's usual place.
    #[serde(default)]
    pub once: bool,
}

impl Place {
    fn same_stores(&self, other: &Self) -> bool {
        self.store == other.store && self.except == other.except
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(tag = "field", content = "value", rename_all = "snake_case")]
pub enum Change {
    Name(String),
    Quantity(Option<Quantity>),
    Checked(bool),
    Place(Place),
    Category(Option<String>),
    /// Ordered from the store, not yet bought.
    InBasket(bool),
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Action {
    Add {
        item_id: String,
        name: String,
        quantity: Option<Quantity>,
        /// Absent unless the user chose: the product's usual one then applies.
        #[serde(default)]
        place: Option<Place>,
        #[serde(default)]
        category: Option<String>,
    },
    Set {
        item_id: String,
        #[serde(flatten)]
        change: Change,
    },
    Delete {
        item_id: String,
    },
    /// Closes a notice. Choosing the other value is a `Set` or `Delete` followed by this.
    Dismiss {
        conflict_id: i64,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct Op {
    /// Unique per change, so it can be resent.
    pub id: String,
    /// The last revision the device had received when the user made the change. A queued change
    /// hides what was received since, so a newer change to the same field keeps the queued one's
    /// `base_rev`; checking it off keeps a queued quantity's, and a delete the lowest among all
    /// queued changes to the item. An add takes the lowest among all queued changes to any item:
    /// by the time it arrives, any line may have its name. Aliased IDs are the same item.
    pub base_rev: i64,
    #[serde(flatten)]
    pub action: Action,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct Request {
    /// Send back what changed after this revision.
    pub since: i64,
    /// The `cursor` received with that revision.
    #[serde(default)]
    pub cursor: String,
    /// Oldest first. A retry must include every change already sent but not yet answered:
    /// the response covers only what changed after `since`.
    #[serde(default)]
    pub ops: Vec<Op>,
    /// Send everything again, without distrusting queued changes: an updated app asks this to
    /// fill the fields its older version did not store.
    #[serde(default)]
    pub resync: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct Item {
    pub id: String,
    pub name: String,
    pub quantity: Option<Quantity>,
    pub checked: bool,
    pub deleted: bool,
    pub place: Place,
    pub category: Option<String>,
    pub in_basket: bool,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct Alias {
    pub alias: String,
    pub item_id: String,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct Conflict {
    pub id: i64,
    pub item_id: String,
    pub kind: String,
    pub theirs: serde_json::Value,
    /// Who made the change that stands ("Alex set 4 L"). Absent for `delete`.
    pub by: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct Response {
    pub revision: i64,
    /// Send back with `since`.
    pub cursor: String,
    /// `items` is the whole list and replaces the phone's copy. The phone must also set `base_rev`
    /// to 0 on changes still queued and drop queued `Dismiss`es: they may date from a history
    /// the server no longer has.
    pub full: bool,
    pub items: Vec<Item>,
    pub aliases: Vec<Alias>,
    /// All open notices for this person (not only new ones).
    pub conflicts: Vec<Conflict>,
    /// The catalog: what changed, or all of it with `full`. Deleted entries say so.
    pub stores: Vec<Store>,
    pub categories: Vec<Category>,
    pub products: Vec<Product>,
}

/// `device` must be registered: notices go to its user.
pub async fn sync(
    pool: &SqlitePool,
    device: &str,
    request: Request,
) -> Result<Response, sqlx::Error> {
    // A restored backup no longer has the history this phone saw: give it the whole list, and
    // trust none of what it says it had seen.
    let stale = request.since > 0
        && (request.cursor.is_empty()
            || token(&mut *pool.acquire().await?, request.since).await? != request.cursor);
    let since = if stale { 0 } else { request.since };
    let from = if request.resync { 0 } else { since };

    // Each change commits on its own: a dropped connection loses nothing already applied.
    for op in &request.ops {
        let mut tx = pool.begin().await?;
        let new = sqlx::query("INSERT OR IGNORE INTO applied_ops (id) VALUES (?)")
            .bind(&op.id)
            .execute(&mut *tx)
            .await?
            .rows_affected()
            == 1;
        // Notice IDs are reused after a restore, so an old dismissal could close another one.
        let outdated = stale && matches!(op.action, Action::Dismiss { .. });
        if new && !outdated {
            let base = if stale { 0 } else { op.base_rev };
            apply(&mut tx, device, base, &op.action).await?;
        }
        tx.commit().await?;
    }

    let mut tx = pool.begin().await?;
    let revision = sqlx::query_scalar("SELECT COALESCE(MAX(rev), 0) FROM revisions")
        .fetch_one(&mut *tx)
        .await?;
    let cursor = token(&mut tx, revision).await?;
    let items = sqlx::query("SELECT * FROM items WHERE rev > ? ORDER BY created_rev")
        .bind(from)
        .fetch_all(&mut *tx)
        .await?
        .iter()
        .map(|row| Stored::read(row).map(Stored::item))
        .collect::<Result<_, _>>()?;
    let aliases = sqlx::query("SELECT alias, item_id FROM aliases WHERE rev > ?")
        .bind(from)
        .fetch_all(&mut *tx)
        .await?
        .iter()
        .map(|r| Alias {
            alias: r.get("alias"),
            item_id: r.get("item_id"),
        })
        .collect();
    let conflicts = sqlx::query(
        "SELECT conflicts.*, users.name AS by_name FROM conflicts
         LEFT JOIN items ON items.id = item_id
         LEFT JOIN devices ON devices.id = CASE kind
             WHEN 'name' THEN name_by
             WHEN 'quantity' THEN qty_by
             WHEN 'bought_quantity' THEN qty_by
             WHEN 'checked' THEN check_by
             WHEN 'place' THEN place_by
             WHEN 'category' THEN category_by
             WHEN 'in_basket' THEN basket_by
         END
         LEFT JOIN users ON users.id = devices.user_id
         WHERE conflicts.user_id = (SELECT user_id FROM devices WHERE id = ?)
         ORDER BY conflicts.id",
    )
    .bind(device)
    .fetch_all(&mut *tx)
    .await?
    .iter()
    .map(|r| Conflict {
        id: r.get("id"),
        item_id: r.get("item_id"),
        kind: r.get("kind"),
        theirs: serde_json::from_str(r.get("theirs")).unwrap_or_default(),
        by: r.get("by_name"),
    })
    .collect();
    let (stores, categories, products) = catalog::changed(&mut tx, from).await?;
    tx.commit().await?;
    Ok(Response {
        revision,
        cursor,
        full: since == 0,
        items,
        aliases,
        conflicts,
        stores,
        categories,
        products,
    })
}

/// A stored item. Each field is `(value, revision, device)` of its last change.
pub(crate) struct Stored {
    id: String,
    pub(crate) name: (String, i64, String),
    quantity: (Option<Quantity>, i64, String),
    checked: (bool, i64, String),
    place: (Place, i64, String),
    category: (Option<String>, i64, String),
    in_basket: (bool, i64, String),
    deleted_by: Option<String>,
    created_rev: i64,
    /// Of its last save. For a deleted item, when it was deleted.
    rev: i64,
}

impl Stored {
    pub(crate) fn read(r: &SqliteRow) -> Result<Self, sqlx::Error> {
        let quantity: Option<String> = r.try_get("quantity")?;
        Ok(Self {
            id: r.try_get("id")?,
            name: (
                r.try_get("name")?,
                r.try_get("name_rev")?,
                r.try_get("name_by")?,
            ),
            quantity: (
                quantity.and_then(|q| serde_json::from_str(&q).ok()),
                r.try_get("qty_rev")?,
                r.try_get("qty_by")?,
            ),
            checked: (
                r.try_get("checked")?,
                r.try_get("check_rev")?,
                r.try_get("check_by")?,
            ),
            place: (
                r.try_get::<Option<String>, _>("place")?
                    .and_then(|p| serde_json::from_str(&p).ok())
                    .unwrap_or_default(),
                r.try_get("place_rev")?,
                r.try_get("place_by")?,
            ),
            category: (
                r.try_get("category")?,
                r.try_get("category_rev")?,
                r.try_get("category_by")?,
            ),
            in_basket: (
                r.try_get("in_basket")?,
                r.try_get("basket_rev")?,
                r.try_get("basket_by")?,
            ),
            deleted_by: r.try_get("deleted_by")?,
            created_rev: r.try_get("created_rev")?,
            rev: r.try_get("rev")?,
        })
    }

    fn item(self) -> Item {
        Item {
            id: self.id,
            name: self.name.0,
            quantity: self.quantity.0,
            checked: self.checked.0,
            deleted: self.deleted_by.is_some(),
            place: self.place.0,
            category: self.category.0,
            in_basket: self.in_basket.0,
        }
    }

    pub(crate) async fn save(
        &self,
        db: &mut SqliteConnection,
        rev: i64,
    ) -> Result<(), sqlx::Error> {
        sqlx::query(
            "INSERT OR REPLACE INTO items (id, name, name_rev, name_by, quantity, qty_rev, qty_by,
             checked, check_rev, check_by, deleted_by, created_rev, rev, place, place_rev, place_by,
             category, category_rev, category_by, in_basket, basket_rev, basket_by)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&self.id)
        .bind(&self.name.0)
        .bind(self.name.1)
        .bind(&self.name.2)
        .bind(self.quantity.0.as_ref().map(json))
        .bind(self.quantity.1)
        .bind(&self.quantity.2)
        .bind(self.checked.0)
        .bind(self.checked.1)
        .bind(&self.checked.2)
        .bind(&self.deleted_by)
        .bind(self.created_rev)
        .bind(rev)
        .bind(json(&self.place.0))
        .bind(self.place.1)
        .bind(&self.place.2)
        .bind(&self.category.0)
        .bind(self.category.1)
        .bind(&self.category.2)
        .bind(self.in_basket.0)
        .bind(self.in_basket.1)
        .bind(&self.in_basket.2)
        .execute(db)
        .await?;
        Ok(())
    }
}

pub(crate) fn json(value: &impl Serialize) -> String {
    serde_json::to_string(value).expect("plain data serializes")
}

pub(crate) async fn next_rev(db: &mut SqliteConnection) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar("INSERT INTO revisions (token) VALUES (hex(randomblob(16))) RETURNING rev")
        .fetch_one(db)
        .await
}

/// Empty for revision 0 and for one this database never had.
async fn token(db: &mut SqliteConnection, rev: i64) -> Result<String, sqlx::Error> {
    let token = sqlx::query_scalar("SELECT token FROM revisions WHERE rev = ?")
        .bind(rev)
        .fetch_optional(db)
        .await?;
    Ok(token.unwrap_or_default())
}

/// The line carrying this name. One still to buy wins over a bought one.
async fn line_named(db: &mut SqliteConnection, name: &str) -> Result<Option<Stored>, sqlx::Error> {
    let product = catalog::product_named(db, name).await?;
    let lines = sqlx::query(
        "SELECT * FROM items WHERE deleted_by IS NULL ORDER BY checked, created_rev DESC",
    )
    .fetch_all(db)
    .await?
    .iter()
    .map(Stored::read)
    .collect::<Result<Vec<_>, _>>()?;
    Ok(lines
        .into_iter()
        .find(|item| means(product.as_ref(), name, &item.name.0)))
}

/// The last line of this name deleted after `base`, and who deleted it.
async fn last_deleted(
    db: &mut SqliteConnection,
    name: &str,
    base: i64,
) -> Result<Option<(String, String)>, sqlx::Error> {
    let product = catalog::product_named(db, name).await?;
    let deleted = sqlx::query(
        "SELECT id, name, deleted_by FROM items
         WHERE deleted_by IS NOT NULL AND rev > ? ORDER BY rev DESC",
    )
    .bind(base)
    .fetch_all(db)
    .await?;
    Ok(deleted
        .iter()
        .find(|row| means(product.as_ref(), name, row.get("name")))
        .map(|row| (row.get("id"), row.get("deleted_by"))))
}

/// `deleted` is back as `line`: tells everyone who had deleted it, except `device`.
async fn tell_deleters(
    db: &mut SqliteConnection,
    deleted: &str,
    first: String,
    line: &str,
    device: &str,
) -> Result<(), sqlx::Error> {
    let mut deleters: Vec<String> =
        sqlx::query_scalar("DELETE FROM deleters WHERE item_id = ? RETURNING device")
            .bind(deleted)
            .fetch_all(&mut *db)
            .await?;
    deleters.push(first);
    for deleter in deleters.iter().filter(|d| *d != device) {
        notify(db, line, deleter, "delete", "null".into()).await?;
    }
    Ok(())
}

/// The item an ID stands for, following merged adds.
async fn find(db: &mut SqliteConnection, id: &str) -> Result<Option<Stored>, sqlx::Error> {
    sqlx::query(
        "SELECT * FROM items WHERE id = COALESCE((SELECT item_id FROM aliases WHERE alias = ?1), ?1)",
    )
    .bind(id)
    .fetch_optional(db)
    .await?
    .map(|r| Stored::read(&r))
    .transpose()
}

async fn touch(
    db: &mut SqliteConnection,
    item: &str,
    device: &str,
    rev: i64,
    added: bool,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO touches (item_id, device, rev, added_rev) VALUES (?, ?, ?, ?)
         ON CONFLICT (item_id, device) DO UPDATE
         SET rev = excluded.rev, added_rev = MAX(added_rev, excluded.added_rev)",
    )
    .bind(item)
    .bind(device)
    .bind(rev)
    .bind(if added { rev } else { 0 })
    .execute(db)
    .await?;
    Ok(())
}

async fn user_of(db: &mut SqliteConnection, device: &str) -> Result<String, sqlx::Error> {
    sqlx::query_scalar("SELECT user_id FROM devices WHERE id = ?")
        .bind(device)
        .fetch_one(db)
        .await
}

/// Tells the person using `device`.
async fn notify(
    db: &mut SqliteConnection,
    item: &str,
    device: &str,
    kind: &str,
    theirs: String,
) -> Result<(), sqlx::Error> {
    let user = user_of(db, device).await?;
    // A changed notice gets a new ID, so answering the old one cannot close it unread.
    sqlx::query(
        "INSERT OR REPLACE INTO conflicts (item_id, user_id, kind, theirs) VALUES (?, ?, ?, ?)",
    )
    .bind(item)
    .bind(user)
    .bind(kind)
    .bind(theirs)
    .execute(db)
    .await?;
    Ok(())
}

async fn settle(
    db: &mut SqliteConnection,
    item: &str,
    device: &str,
    kind: &str,
) -> Result<(), sqlx::Error> {
    let user = user_of(db, device).await?;
    sqlx::query("DELETE FROM conflicts WHERE item_id = ? AND user_id = ? AND kind = ?")
        .bind(item)
        .bind(user)
        .bind(kind)
        .execute(db)
        .await?;
    Ok(())
}

async fn apply(
    db: &mut SqliteConnection,
    device: &str,
    base: i64,
    action: &Action,
) -> Result<(), sqlx::Error> {
    match action {
        Action::Add {
            item_id,
            name,
            quantity,
            place,
            category,
        } => {
            let new = NewItem {
                id: item_id,
                name,
                quantity,
                place,
                category,
            };
            add(db, device, base, new).await
        }
        Action::Set { item_id, change } => set(db, device, base, item_id, change).await,
        Action::Delete { item_id } => delete(db, device, base, item_id).await,
        Action::Dismiss { conflict_id } => {
            let user = user_of(db, device).await?;
            sqlx::query("DELETE FROM conflicts WHERE id = ? AND user_id = ?")
                .bind(conflict_id)
                .bind(user)
                .execute(db)
                .await?;
            Ok(())
        }
    }
}

/// Names that differ only by case or spacing are the same.
pub(crate) fn normal(name: &str) -> String {
    name.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

fn same_name(a: &str, b: &str) -> bool {
    normal(a) == normal(b)
}

/// Whether `other` is `name`, or another name of its product.
fn means(product: Option<&Product>, name: &str, other: &str) -> bool {
    same_name(name, other) || product.is_some_and(|p| p.is_named(other))
}

struct NewItem<'a> {
    id: &'a str,
    name: &'a str,
    quantity: &'a Option<Quantity>,
    place: &'a Option<Place>,
    category: &'a Option<String>,
}

async fn add(
    db: &mut SqliteConnection,
    device: &str,
    base: i64,
    new: NewItem<'_>,
) -> Result<(), sqlx::Error> {
    let NewItem {
        id,
        name,
        quantity,
        place,
        category,
    } = new;
    if find(db, id).await?.is_some() {
        return Ok(());
    }
    let known = catalog::product_named(db, name).await?;
    // Added under an alias: the line takes the product's name ("milk" finds "lait").
    let name = match &known {
        Some(product) if !same_name(&product.name, name) => product.name.as_str(),
        _ => name,
    };
    let usual_place = known.as_ref().map(|p| p.place.clone()).unwrap_or_default();
    let usual_category = known.as_ref().and_then(|p| p.category.clone());
    let existing = line_named(db, name).await?;

    let rev = next_rev(db).await?;
    let Some(mut item) = existing else {
        let item = Stored {
            id: id.into(),
            name: (name.into(), rev, device.into()),
            // Revision 0: an empty value is not a change anyone can conflict with.
            quantity: (
                quantity.clone(),
                quantity.as_ref().map_or(0, |_| rev),
                device.into(),
            ),
            checked: (false, 0, device.into()),
            // A remembered value is nobody's change either: revision 0.
            place: (
                place.clone().unwrap_or(usual_place),
                place.as_ref().map_or(0, |_| rev),
                device.into(),
            ),
            category: (
                category.clone().or(usual_category),
                category.as_ref().map_or(0, |_| rev),
                device.into(),
            ),
            in_basket: (false, 0, device.into()),
            deleted_by: None,
            created_rev: rev,
            rev,
        };
        touch(db, id, device, rev, true).await?;
        // Someone else deleted it, unknown to this device: they are told it is back.
        if let Some((deleted, deleter)) = last_deleted(db, name, base).await? {
            tell_deleters(db, &deleted, deleter, id, device).await?;
        }
        item.save(db, rev).await?;
        catalog::ensure_product(db, name, rev).await?;
        if place.is_some() || category.is_some() {
            let chosen = category.as_ref().map(|_| &item.category.0);
            catalog::remember(db, name, place.as_ref(), chosen, rev).await?;
        }
        return Ok(());
    };

    sqlx::query("INSERT INTO aliases (alias, item_id, rev) VALUES (?, ?, ?)")
        .bind(id)
        .bind(&item.id)
        .bind(rev)
        .execute(&mut *db)
        .await?;
    touch(db, &item.id, device, rev, true).await?;
    let unseen = |rev: i64, by: &str| rev > base && by != device;
    // Adding something this device knows was bought puts it back on the list.
    let buy_again = item.checked.0 && !unseen(item.checked.1, &item.checked.2);
    // It goes back to the usual store and category, which may have changed since it was bought.
    if buy_again && known.is_some() {
        if !unseen(item.place.1, &item.place.2) {
            item.place = (usual_place, 0, device.into());
        }
        if !unseen(item.category.1, &item.category.2) {
            item.category = (usual_category, 0, device.into());
        }
    }
    // A new revision even if nothing else changes, so the device gets the line it merged into.
    item.save(db, rev).await?;

    if buy_again {
        set(db, device, base, id, &Change::Checked(false)).await?;
    } else if item.checked.0 {
        // Bought without this device knowing: it stays bought, but the adder is told.
        notify(db, &item.id, device, "checked", json(&false)).await?;
    }
    // The new quantity replaces the old one, under the usual conflict rules.
    if quantity.is_some() || (buy_again && !unseen(item.quantity.1, &item.quantity.2)) {
        set(db, device, base, id, &Change::Quantity(quantity.clone())).await?;
    }
    // A store or category chosen while adding changes the line, under the same rules.
    if let Some(place) = place {
        set(db, device, base, id, &Change::Place(place.clone())).await?;
    }
    if category.is_some() {
        set(db, device, base, id, &Change::Category(category.clone())).await?;
    }
    Ok(())
}

async fn set(
    db: &mut SqliteConnection,
    device: &str,
    base: i64,
    id: &str,
    change: &Change,
) -> Result<(), sqlx::Error> {
    let Some(mut item) = find(db, id).await? else {
        return Ok(());
    };
    let rev = next_rev(db).await?;
    let mut revived_from = None;
    if let Some(deleter) = item.deleted_by.clone() {
        // Deleted before this edit arrived. If the editor had not seen that, the item comes back.
        if deleter == device || base >= item.rev {
            return Ok(());
        }
        revived_from = Some((item.id.clone(), deleter));
        // Added again since: the edit goes to that line, so the name keeps one line.
        if let Some(line) = line_named(db, &item.name.0).await? {
            sqlx::query("UPDATE aliases SET item_id = ?, rev = ? WHERE item_id = ?")
                .bind(&line.id)
                .bind(rev)
                .bind(&item.id)
                .execute(&mut *db)
                .await?;
            sqlx::query("INSERT INTO aliases (alias, item_id, rev) VALUES (?, ?, ?)")
                .bind(&item.id)
                .bind(&line.id)
                .bind(rev)
                .execute(&mut *db)
                .await?;
            item = line;
        }
        item.deleted_by = None;
    }
    touch(db, &item.id, device, rev, false).await?;

    /// The first change to reach the server stays. A device never conflicts with itself.
    fn write<T: Clone + PartialEq>(
        field: &mut (T, i64, String),
        value: &T,
        device: &str,
        base: i64,
        rev: i64,
    ) -> bool {
        if field.0 == *value {
            return true;
        }
        if field.1 > base && field.2 != device {
            return false;
        }
        *field = (value.clone(), rev, device.into());
        true
    }

    let (kind, accepted, theirs) = match change {
        Change::Name(v) => ("name", write(&mut item.name, v, device, base, rev), json(v)),
        Change::Quantity(v) => (
            "quantity",
            write(&mut item.quantity, v, device, base, rev),
            json(v),
        ),
        Change::Checked(v) => (
            "checked",
            write(&mut item.checked, v, device, base, rev),
            json(v),
        ),
        // "Just this time" alone is no disagreement about where to buy it.
        Change::Place(v) => (
            "place",
            item.place.0.same_stores(v) || write(&mut item.place, v, device, base, rev),
            json(v),
        ),
        Change::Category(v) => (
            "category",
            write(&mut item.category, v, device, base, rev),
            json(v),
        ),
        Change::InBasket(v) => (
            "in_basket",
            write(&mut item.in_basket, v, device, base, rev),
            json(v),
        ),
    };
    if accepted {
        settle(db, &item.id, device, kind).await?;
    } else {
        notify(db, &item.id, device, kind, theirs).await?;
    }

    let buyer = item.checked.2.clone();
    match change {
        // Bought: open choices no longer matter.
        Change::Checked(true) if accepted && item.checked.1 == rev => {
            // A refused delete is not settled by a purchase: its person must still be told.
            sqlx::query(
                "DELETE FROM conflicts WHERE item_id = ?
                 AND kind NOT IN ('bought_quantity', 'delete')",
            )
            .bind(&item.id)
            .execute(&mut *db)
            .await?;
            // Someone asked for it again, unknown to the buyer.
            let adders: Vec<String> = sqlx::query_scalar(
                "SELECT device FROM touches WHERE item_id = ? AND device <> ? AND added_rev > ?",
            )
            .bind(&item.id)
            .bind(device)
            .bind(base)
            .fetch_all(&mut *db)
            .await?;
            for adder in adders {
                notify(db, &item.id, &adder, "checked", json(&false)).await?;
            }
            // The buyer had not seen the latest quantity.
            if item.quantity.1 > base && item.quantity.2 != device {
                notify(
                    db,
                    &item.id,
                    device,
                    "bought_quantity",
                    json(&item.quantity.0),
                )
                .await?;
            }
        }
        Change::Checked(false) if accepted => {
            // Back on the list: nothing left to tell the buyer, or whoever wanted it back.
            sqlx::query(
                "DELETE FROM conflicts WHERE item_id = ?
                 AND (kind = 'bought_quantity' OR (kind = 'checked' AND theirs = 'false'))",
            )
            .bind(&item.id)
            .execute(&mut *db)
            .await?;
        }
        Change::Quantity(_) if item.quantity.1 == rev && item.checked.0 && buyer != device => {
            notify(
                db,
                &item.id,
                &buyer,
                "bought_quantity",
                json(&item.quantity.0),
            )
            .await?;
        }
        _ => {}
    }
    // Only what actually changed has this revision.
    match change {
        // Ordered from one store, or for a purchase now over: the mark no longer holds. Clearing
        // it is a change like any other, so a late mark is asked about.
        Change::Place(v) if accepted => {
            if item.place.1 == rev {
                clear_basket(db, &mut item, device, base, rev).await?;
            }
            catalog::remember(db, &item.name.0, Some(v), None, rev).await?;
        }
        Change::Checked(false) if item.checked.1 == rev => {
            clear_basket(db, &mut item, device, base, rev).await?;
        }
        Change::Checked(true) if item.checked.1 == rev => {
            catalog::bought(db, &item.name.0, rev).await?;
        }
        Change::Category(v) if item.category.1 == rev => {
            catalog::remember(db, &item.name.0, None, Some(v), rev).await?;
        }
        // A new name keeps the line's store and category.
        Change::Name(_)
            if item.name.1 == rev && catalog::product_named(db, &item.name.0).await?.is_none() =>
        {
            let category = Some(&item.category.0);
            catalog::remember(db, &item.name.0, Some(&item.place.0), category, rev).await?;
        }
        _ => {}
    }
    if let Some((deleted, deleter)) = revived_from {
        tell_deleters(db, &deleted, deleter, &item.id, device).await?;
    }
    item.save(db, rev).await
}

/// Moved to another store, or back on the list: not ordered any more.
async fn clear_basket(
    db: &mut SqliteConnection,
    item: &mut Stored,
    device: &str,
    base: i64,
    rev: i64,
) -> Result<(), sqlx::Error> {
    let (marked, at, by) = &item.in_basket;
    // Someone ordered it, unknown to this device: they are told.
    if *marked && !item.checked.0 && *at > base && by != device {
        notify(db, &item.id, by, "in_basket", json(&true)).await?;
    }
    item.in_basket = (false, rev, device.into());
    Ok(())
}

async fn delete(
    db: &mut SqliteConnection,
    device: &str,
    base: i64,
    id: &str,
) -> Result<(), sqlx::Error> {
    let Some(mut item) = find(db, id).await? else {
        return Ok(());
    };
    if let Some(first) = &item.deleted_by {
        // Deleted by someone else, unknown to this device: it is told if the item is or comes back.
        if first != device && item.rev > base {
            if let Some(line) = line_named(db, &item.name.0).await? {
                notify(db, &line.id, device, "delete", "null".into()).await?;
            } else {
                sqlx::query("INSERT OR IGNORE INTO deleters (item_id, device) VALUES (?, ?)")
                    .bind(&item.id)
                    .bind(device)
                    .execute(db)
                    .await?;
            }
        }
        return Ok(());
    }
    let unseen: bool = sqlx::query_scalar(
        // Or a merge the device does not know of, on either side: it showed two lines and meant
        // to remove one.
        "SELECT EXISTS (SELECT 1 FROM touches WHERE item_id = ?1 AND device <> ?2 AND rev > ?3)
             OR EXISTS (SELECT 1 FROM aliases WHERE (alias = ?4 OR item_id = ?1) AND rev > ?3)",
    )
    .bind(&item.id)
    .bind(device)
    .bind(base)
    .bind(id)
    .fetch_one(&mut *db)
    .await?;
    if unseen {
        notify(db, &item.id, device, "delete", "null".into()).await?;
        // A new revision, so the deleting device gets the item back.
        let rev = next_rev(db).await?;
        return item.save(db, rev).await;
    }
    sqlx::query("DELETE FROM conflicts WHERE item_id = ?")
        .bind(&item.id)
        .execute(&mut *db)
        .await?;
    item.deleted_by = Some(device.into());
    let rev = next_rev(db).await?;
    item.save(db, rev).await
}
