//! Stores, categories and what is remembered about each product. Phones receive them with the
//! list, but edit them online only: nothing here is queued, so nothing here conflicts.

use serde::{Deserialize, Serialize};
use sqlx::{Row, SqliteConnection, SqlitePool, sqlite::SqliteRow};
use utoipa::ToSchema;

use crate::sync::{Place, Stored, json, next_rev, normal};

const NAME_MAX: usize = 100;

/// Weekdays, 0 for Monday.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct Schedule {
    pub deadline: u8,
    pub delivery: u8,
}

/// Replaces the usual schedule for the order whose deadline falls in one week.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct WeekSchedule {
    /// The Monday of that week, `YYYY-MM-DD`.
    pub week: String,
    pub deadline: u8,
    pub delivery: u8,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct Store {
    pub id: String,
    pub name: String,
    /// Categories as met in this store. Those not listed follow, in the household's order.
    pub category_order: Vec<String>,
    pub schedule: Option<Schedule>,
    pub once: Option<WeekSchedule>,
    pub archived: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct Category {
    pub id: String,
    /// Absent for a starting category: the app names it.
    pub name: Option<String>,
    pub position: i64,
    pub deleted: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct Product {
    pub id: String,
    pub name: String,
    pub aliases: Vec<String>,
    pub place: Place,
    pub category: Option<String>,
    pub purchases: i64,
    pub deleted: bool,
}

impl Product {
    pub(crate) fn is_named(&self, name: &str) -> bool {
        let name = normal(name);
        normal(&self.name) == name || self.aliases.iter().any(|a| normal(a) == name)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum CatalogChange {
    /// Creates the store or renames it, and archives or restores it.
    Store {
        id: String,
        name: String,
        archived: bool,
    },
    StoreSchedule {
        id: String,
        schedule: Option<Schedule>,
        once: Option<WeekSchedule>,
    },
    StoreOrder {
        id: String,
        category_order: Vec<String>,
    },
    /// Creates the category, last, or renames it.
    Category {
        id: String,
        name: String,
    },
    /// The household's order, first to last.
    CategoryOrder {
        ids: Vec<String>,
    },
    CategoryDelete {
        id: String,
    },
    Product {
        id: String,
        name: String,
        aliases: Vec<String>,
        place: Place,
        category: Option<String>,
    },
    /// `from` becomes another name for `into`, and its lines on the list take that name.
    ProductMerge {
        from: String,
        into: String,
    },
    /// Forgets what was remembered. Lines on the list stay.
    ProductDelete {
        id: String,
    },
}

#[derive(Debug)]
pub enum CatalogError {
    Unknown,
    /// Another product already answers to one of these names.
    NameTaken,
    Invalid,
    Database(sqlx::Error),
}

impl From<sqlx::Error> for CatalogError {
    fn from(e: sqlx::Error) -> Self {
        Self::Database(e)
    }
}

fn parse<T: serde::de::DeserializeOwned>(
    row: &SqliteRow,
    column: &str,
) -> Result<Option<T>, sqlx::Error> {
    let text: Option<String> = row.try_get(column)?;
    Ok(text.and_then(|t| serde_json::from_str(&t).ok()))
}

fn read_store(r: &SqliteRow) -> Result<Store, sqlx::Error> {
    Ok(Store {
        id: r.try_get("id")?,
        name: r.try_get("name")?,
        category_order: parse(r, "category_order")?.unwrap_or_default(),
        schedule: parse(r, "schedule")?,
        once: parse(r, "once")?,
        archived: r.try_get("archived")?,
    })
}

fn read_product(r: &SqliteRow) -> Result<Product, sqlx::Error> {
    Ok(Product {
        id: r.try_get("id")?,
        name: r.try_get("name")?,
        aliases: parse(r, "aliases")?.unwrap_or_default(),
        place: parse(r, "place")?.unwrap_or_default(),
        category: r.try_get("category")?,
        purchases: r.try_get("purchases")?,
        deleted: r.try_get("deleted")?,
    })
}

/// What changed after `since`; everything from 0.
pub(crate) async fn changed(
    db: &mut SqliteConnection,
    since: i64,
) -> Result<(Vec<Store>, Vec<Category>, Vec<Product>), sqlx::Error> {
    let stores = sqlx::query("SELECT * FROM stores WHERE rev > ?1 OR ?1 = 0 ORDER BY rowid")
        .bind(since)
        .fetch_all(&mut *db)
        .await?
        .iter()
        .map(read_store)
        .collect::<Result<_, _>>()?;
    let categories =
        sqlx::query("SELECT * FROM categories WHERE rev > ?1 OR ?1 = 0 ORDER BY position")
            .bind(since)
            .fetch_all(&mut *db)
            .await?
            .iter()
            .map(|r| {
                Ok(Category {
                    id: r.try_get("id")?,
                    name: r.try_get("name")?,
                    position: r.try_get("position")?,
                    deleted: r.try_get("deleted")?,
                })
            })
            .collect::<Result<_, sqlx::Error>>()?;
    let products = sqlx::query("SELECT * FROM products WHERE rev > ?1 OR ?1 = 0 ORDER BY rowid")
        .bind(since)
        .fetch_all(db)
        .await?
        .iter()
        .map(read_product)
        .collect::<Result<_, _>>()?;
    Ok((stores, categories, products))
}

async fn products(db: &mut SqliteConnection) -> Result<Vec<Product>, sqlx::Error> {
    sqlx::query("SELECT * FROM products WHERE deleted = 0 ORDER BY rowid")
        .fetch_all(db)
        .await?
        .iter()
        .map(read_product)
        .collect()
}

/// The product answering to this name, as its own or as an alias.
pub(crate) async fn product_named(
    db: &mut SqliteConnection,
    name: &str,
) -> Result<Option<Product>, sqlx::Error> {
    Ok(products(db).await?.into_iter().find(|p| p.is_named(name)))
}

async fn save_product(db: &mut SqliteConnection, p: &Product, rev: i64) -> Result<(), sqlx::Error> {
    // Not `INSERT OR REPLACE`, which would forget the day of the last purchase.
    sqlx::query(
        "INSERT INTO products (id, name, aliases, place, category, purchases, deleted, rev)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?)
         ON CONFLICT (id) DO UPDATE SET name = excluded.name, aliases = excluded.aliases,
         place = excluded.place, category = excluded.category, purchases = excluded.purchases,
         deleted = excluded.deleted, rev = excluded.rev",
    )
    .bind(&p.id)
    .bind(&p.name)
    .bind(json(&p.aliases))
    .bind(json(&p.place))
    .bind(&p.category)
    .bind(p.purchases)
    .bind(p.deleted)
    .bind(rev)
    .execute(db)
    .await?;
    Ok(())
}

/// The product of this name, created if the name is new.
pub(crate) async fn ensure_product(
    db: &mut SqliteConnection,
    name: &str,
    rev: i64,
) -> Result<Product, sqlx::Error> {
    if let Some(product) = product_named(db, name).await? {
        return Ok(product);
    }
    let product = Product {
        id: sqlx::query_scalar("SELECT lower(hex(randomblob(16)))")
            .fetch_one(&mut *db)
            .await?,
        name: name.trim().into(),
        aliases: Vec::new(),
        place: Place::default(),
        category: None,
        purchases: 0,
        deleted: false,
    };
    save_product(db, &product, rev).await?;
    Ok(product)
}

/// The user chose a store or category for this name: it is the usual one from now on.
pub(crate) async fn remember(
    db: &mut SqliteConnection,
    name: &str,
    place: Option<&Place>,
    category: Option<&Option<String>>,
    rev: i64,
) -> Result<(), sqlx::Error> {
    let mut product = ensure_product(db, name, rev).await?;
    // "Just this time" says nothing about the usual store.
    if let Some(place) = place.filter(|p| !p.once) {
        product.place = place.clone();
    }
    if let Some(category) = category {
        product.category = category.clone();
    }
    save_product(db, &product, rev).await
}

pub(crate) async fn bought(
    db: &mut SqliteConnection,
    name: &str,
    rev: i64,
) -> Result<(), sqlx::Error> {
    let product = ensure_product(db, name, rev).await?;
    sqlx::query(
        "UPDATE products SET purchases = purchases + 1, bought_on = date('now', 'localtime'),
         rev = ? WHERE id = ? AND bought_on IS NOT date('now', 'localtime')",
    )
    .bind(rev)
    .bind(product.id)
    .execute(db)
    .await?;
    Ok(())
}

fn valid_name(name: &str) -> Result<String, CatalogError> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > NAME_MAX {
        return Err(CatalogError::Invalid);
    }
    Ok(name.into())
}

async fn find_store(db: &mut SqliteConnection, id: &str) -> Result<Option<Store>, sqlx::Error> {
    sqlx::query("SELECT * FROM stores WHERE id = ?")
        .bind(id)
        .fetch_optional(db)
        .await?
        .map(|r| read_store(&r))
        .transpose()
}

async fn save_store(db: &mut SqliteConnection, s: &Store, rev: i64) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO stores (id, name, category_order, schedule, once, archived, rev)
         VALUES (?, ?, ?, ?, ?, ?, ?)
         ON CONFLICT (id) DO UPDATE SET name = excluded.name,
         category_order = excluded.category_order, schedule = excluded.schedule,
         once = excluded.once, archived = excluded.archived, rev = excluded.rev",
    )
    .bind(&s.id)
    .bind(&s.name)
    .bind(json(&s.category_order))
    .bind(s.schedule.as_ref().map(json))
    .bind(s.once.as_ref().map(json))
    .bind(s.archived)
    .bind(rev)
    .execute(db)
    .await?;
    Ok(())
}

/// Gives the lines carrying one of `old` names the name `new`, as a change made by `device`.
async fn rename_lines(
    db: &mut SqliteConnection,
    old: &[String],
    new: &str,
    device: &str,
    rev: i64,
) -> Result<(), sqlx::Error> {
    let old: Vec<String> = old.iter().map(|n| normal(n)).collect();
    for row in sqlx::query("SELECT * FROM items WHERE deleted_by IS NULL")
        .fetch_all(&mut *db)
        .await?
    {
        let mut item = Stored::read(&row)?;
        if item.name.0 != new && old.contains(&normal(&item.name.0)) {
            item.name = (new.into(), rev, device.into());
            item.save(db, rev).await?;
        }
    }
    Ok(())
}

/// Applies one change made on `device`, all of it or nothing.
pub async fn change(
    pool: &SqlitePool,
    device: &str,
    change: CatalogChange,
) -> Result<(), CatalogError> {
    let mut tx = pool.begin().await?;
    let rev = next_rev(&mut tx).await?;
    apply(&mut tx, device, rev, change).await?;
    tx.commit().await?;
    Ok(())
}

async fn apply(
    db: &mut SqliteConnection,
    device: &str,
    rev: i64,
    change: CatalogChange,
) -> Result<(), CatalogError> {
    match change {
        CatalogChange::Store { id, name, archived } => {
            let name = valid_name(&name)?;
            let mut store = find_store(db, &id).await?.unwrap_or(Store {
                id,
                name: String::new(),
                category_order: Vec::new(),
                schedule: None,
                once: None,
                archived,
            });
            store.name = name;
            store.archived = archived;
            save_store(db, &store, rev).await?;
        }
        CatalogChange::StoreSchedule { id, schedule, once } => {
            let days = schedule
                .iter()
                .flat_map(|s| [s.deadline, s.delivery])
                .chain(once.iter().flat_map(|o| [o.deadline, o.delivery]));
            if days.into_iter().any(|day| day > 6)
                || once.as_ref().is_some_and(|o| o.week.len() != 10)
            {
                return Err(CatalogError::Invalid);
            }
            let mut store = find_store(db, &id).await?.ok_or(CatalogError::Unknown)?;
            store.schedule = schedule;
            store.once = once;
            save_store(db, &store, rev).await?;
        }
        CatalogChange::StoreOrder { id, category_order } => {
            let mut store = find_store(db, &id).await?.ok_or(CatalogError::Unknown)?;
            store.category_order = category_order;
            save_store(db, &store, rev).await?;
        }
        CatalogChange::Category { id, name } => {
            let name = valid_name(&name)?;
            sqlx::query(
                "INSERT INTO categories (id, name, position, rev)
                 VALUES (?1, ?2, (SELECT COALESCE(MAX(position), -1) + 1 FROM categories), ?3)
                 ON CONFLICT (id) DO UPDATE SET name = ?2, deleted = 0, rev = ?3",
            )
            .bind(id)
            .bind(name)
            .bind(rev)
            .execute(db)
            .await?;
        }
        CatalogChange::CategoryOrder { ids } => {
            for (position, id) in (0_i64..).zip(ids) {
                sqlx::query("UPDATE categories SET position = ?, rev = ? WHERE id = ?")
                    .bind(position)
                    .bind(rev)
                    .bind(id)
                    .execute(&mut *db)
                    .await?;
            }
        }
        CatalogChange::CategoryDelete { id } => {
            // Items and products keep the ID, which the app shows as no category.
            sqlx::query("UPDATE categories SET deleted = 1, rev = ? WHERE id = ?")
                .bind(rev)
                .bind(id)
                .execute(db)
                .await?;
        }
        CatalogChange::Product {
            id,
            name,
            aliases,
            place,
            category,
        } => {
            let name = valid_name(&name)?;
            let mut others = products(db).await?;
            let at = others.iter().position(|p| p.id == id);
            let mut product = others.remove(at.ok_or(CatalogError::Unknown)?);
            let mut kept: Vec<String> = Vec::new();
            for alias in aliases.iter().filter(|a| !a.trim().is_empty()) {
                let alias = valid_name(alias)?;
                let known = kept
                    .iter()
                    .chain([&name])
                    .any(|n| normal(n) == normal(&alias));
                if !known {
                    kept.push(alias);
                }
            }
            if kept
                .iter()
                .chain([&name])
                .any(|n| others.iter().any(|p| p.is_named(n)))
            {
                return Err(CatalogError::NameTaken);
            }
            if name != product.name {
                rename_lines(db, std::slice::from_ref(&product.name), &name, device, rev).await?;
            }
            product.name = name;
            product.aliases = kept;
            product.place = Place {
                once: false,
                ..place
            };
            product.category = category;
            save_product(db, &product, rev).await?;
        }
        CatalogChange::ProductMerge { from, into } => {
            let all = products(db).await?;
            let get = |id: &str| all.iter().find(|p| p.id == id).cloned();
            let (Some(mut from), Some(mut into)) = (get(&from), get(&into)) else {
                return Err(CatalogError::Unknown);
            };
            if from.id == into.id {
                return Err(CatalogError::Invalid);
            }
            let mut names = vec![from.name.clone()];
            names.append(&mut from.aliases);
            rename_lines(db, &names, &into.name, device, rev).await?;
            into.aliases.append(&mut names);
            into.purchases += from.purchases;
            if into.place == Place::default() {
                into.place = from.place.clone();
            }
            into.category = into.category.or_else(|| from.category.clone());
            save_product(db, &into, rev).await?;
            from.deleted = true;
            save_product(db, &from, rev).await?;
        }
        CatalogChange::ProductDelete { id } => {
            sqlx::query("UPDATE products SET deleted = 1, rev = ? WHERE id = ?")
                .bind(rev)
                .bind(id)
                .execute(db)
                .await?;
        }
    }
    Ok(())
}
