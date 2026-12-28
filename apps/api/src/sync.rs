//! The only owner of the list. A device sends its queued changes and gets back everything that
//! changed since the revision it last saw. The conflict rules are in `docs/PLAN.md`, "Sync".

use serde::{Deserialize, Serialize};
use sqlx::{Row, SqliteConnection, SqlitePool, sqlite::SqliteRow};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Quantity {
    pub amount: f64,
    pub unit: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "field", content = "value", rename_all = "snake_case")]
pub enum Change {
    Name(String),
    Quantity(Option<Quantity>),
    Checked(bool),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Action {
    Add {
        item_id: String,
        name: String,
        quantity: Option<Quantity>,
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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Op {
    /// Unique per change, so it can be resent.
    pub id: String,
    /// The last revision the device had received when the user made the change.
    pub base_rev: i64,
    #[serde(flatten)]
    pub action: Action,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Request {
    /// Send back what changed after this revision.
    pub since: i64,
    /// Oldest first. A retry must include every change already sent but not yet answered:
    /// the response covers only what changed after `since`.
    #[serde(default)]
    pub ops: Vec<Op>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Item {
    pub id: String,
    pub name: String,
    pub quantity: Option<Quantity>,
    pub checked: bool,
    pub deleted: bool,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Alias {
    pub alias: String,
    pub item_id: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Conflict {
    pub id: i64,
    pub item_id: String,
    pub kind: String,
    pub theirs: serde_json::Value,
    /// Who made the change that stands ("Alex set 4 L"). Absent for `delete`.
    pub by: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Response {
    pub revision: i64,
    pub items: Vec<Item>,
    pub aliases: Vec<Alias>,
    /// All open notices for this person (not only new ones).
    pub conflicts: Vec<Conflict>,
}

/// `device` must be registered: notices go to its user.
pub async fn sync(
    pool: &SqlitePool,
    device: &str,
    request: Request,
) -> Result<Response, sqlx::Error> {
    // Each change commits on its own: a dropped connection loses nothing already applied.
    for op in &request.ops {
        let mut tx = pool.begin().await?;
        let new = sqlx::query("INSERT OR IGNORE INTO applied_ops (id) VALUES (?)")
            .bind(&op.id)
            .execute(&mut *tx)
            .await?
            .rows_affected()
            == 1;
        if new {
            apply(&mut tx, device, op).await?;
        }
        tx.commit().await?;
    }

    let mut tx = pool.begin().await?;
    let revision = sqlx::query_scalar("SELECT value FROM revision")
        .fetch_one(&mut *tx)
        .await?;
    let items = sqlx::query("SELECT * FROM items WHERE rev > ? ORDER BY created_rev")
        .bind(request.since)
        .fetch_all(&mut *tx)
        .await?
        .iter()
        .map(|row| Stored::read(row).map(Stored::item))
        .collect::<Result<_, _>>()?;
    let aliases = sqlx::query("SELECT alias, item_id FROM aliases WHERE rev > ?")
        .bind(request.since)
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
    tx.commit().await?;
    Ok(Response {
        revision,
        items,
        aliases,
        conflicts,
    })
}

/// A stored item. Each field is `(value, revision, device)` of its last change.
struct Stored {
    id: String,
    name: (String, i64, String),
    quantity: (Option<Quantity>, i64, String),
    checked: (bool, i64, String),
    deleted_by: Option<String>,
    created_by: String,
    created_rev: i64,
}

impl Stored {
    fn read(r: &SqliteRow) -> Result<Self, sqlx::Error> {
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
            deleted_by: r.try_get("deleted_by")?,
            created_by: r.try_get("created_by")?,
            created_rev: r.try_get("created_rev")?,
        })
    }

    fn item(self) -> Item {
        Item {
            id: self.id,
            name: self.name.0,
            quantity: self.quantity.0,
            checked: self.checked.0,
            deleted: self.deleted_by.is_some(),
        }
    }

    async fn save(&self, db: &mut SqliteConnection, rev: i64) -> Result<(), sqlx::Error> {
        sqlx::query(
            "INSERT OR REPLACE INTO items (id, name, name_rev, name_by, quantity, qty_rev, qty_by,
             checked, check_rev, check_by, deleted_by, created_by, created_rev, rev)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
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
        .bind(&self.created_by)
        .bind(self.created_rev)
        .bind(rev)
        .execute(db)
        .await?;
        Ok(())
    }
}

fn json(value: &impl Serialize) -> String {
    serde_json::to_string(value).expect("plain data serializes")
}

async fn next_rev(db: &mut SqliteConnection) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar("UPDATE revision SET value = value + 1 RETURNING value")
        .fetch_one(db)
        .await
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
) -> Result<(), sqlx::Error> {
    sqlx::query("INSERT OR REPLACE INTO touches (item_id, device, rev) VALUES (?, ?, ?)")
        .bind(item)
        .bind(device)
        .bind(rev)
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
    sqlx::query(
        "INSERT INTO conflicts (item_id, user_id, kind, theirs) VALUES (?, ?, ?, ?)
         ON CONFLICT (item_id, user_id, kind) DO UPDATE SET theirs = excluded.theirs",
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

async fn apply(db: &mut SqliteConnection, device: &str, op: &Op) -> Result<(), sqlx::Error> {
    match &op.action {
        Action::Add {
            item_id,
            name,
            quantity,
        } => add(db, device, op.base_rev, item_id, name, quantity).await,
        Action::Set { item_id, change } => set(db, device, op.base_rev, item_id, change).await,
        Action::Delete { item_id } => delete(db, device, op.base_rev, item_id).await,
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

fn same_name(a: &str, b: &str) -> bool {
    let normal = |s: &str| {
        s.split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_lowercase()
    };
    normal(a) == normal(b)
}

async fn add(
    db: &mut SqliteConnection,
    device: &str,
    base: i64,
    id: &str,
    name: &str,
    quantity: &Option<Quantity>,
) -> Result<(), sqlx::Error> {
    if find(db, id).await?.is_some() {
        return Ok(());
    }
    // One line per name. A line still to buy wins over a bought one.
    let existing = sqlx::query(
        "SELECT * FROM items WHERE deleted_by IS NULL ORDER BY checked, created_rev DESC",
    )
    .fetch_all(&mut *db)
    .await?
    .iter()
    .map(Stored::read)
    .collect::<Result<Vec<_>, _>>()?
    .into_iter()
    .find(|item| same_name(&item.name.0, name));

    let rev = next_rev(db).await?;
    let Some(item) = existing else {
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
            deleted_by: None,
            created_by: device.into(),
            created_rev: rev,
        };
        touch(db, id, device, rev).await?;
        return item.save(db, rev).await;
    };

    sqlx::query("INSERT INTO aliases (alias, item_id, rev) VALUES (?, ?, ?)")
        .bind(id)
        .bind(&item.id)
        .bind(rev)
        .execute(&mut *db)
        .await?;
    touch(db, &item.id, device, rev).await?;
    // A new revision even if nothing else changes, so the device gets the line it merged into.
    item.save(db, rev).await?;

    let unseen = |rev: i64, by: &str| rev > base && by != device;
    // Adding something this device knows was bought puts it back on the list.
    let buy_again = item.checked.0 && !unseen(item.checked.1, &item.checked.2);
    if buy_again {
        set(db, device, base, id, &Change::Checked(false)).await?;
    }
    // The new quantity replaces the old one, under the usual conflict rules.
    if quantity.is_some() || (buy_again && !unseen(item.quantity.1, &item.quantity.2)) {
        set(db, device, base, id, &Change::Quantity(quantity.clone())).await?;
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
        let deleted_rev: i64 = sqlx::query_scalar("SELECT rev FROM items WHERE id = ?")
            .bind(&item.id)
            .fetch_one(&mut *db)
            .await?;
        if deleter == device || base >= deleted_rev {
            return Ok(());
        }
        item.deleted_by = None;
        revived_from = Some(deleter);
    }
    touch(db, &item.id, device, rev).await?;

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
            sqlx::query("DELETE FROM conflicts WHERE item_id = ? AND kind <> 'bought_quantity'")
                .bind(&item.id)
                .execute(&mut *db)
                .await?;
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
            sqlx::query("DELETE FROM conflicts WHERE item_id = ? AND kind = 'bought_quantity'")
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
    // After the purchase cleanup above, so both sync orders tell the person who deleted.
    if let Some(deleter) = revived_from {
        notify(db, &item.id, &deleter, "delete", "null".into()).await?;
    }
    item.save(db, rev).await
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
    if item.deleted_by.is_some() {
        return Ok(());
    }
    let unseen: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM touches WHERE item_id = ? AND device <> ? AND rev > ?)",
    )
    .bind(&item.id)
    .bind(device)
    .bind(base)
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
