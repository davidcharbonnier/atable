//! The grocery-list conflict table of `docs/PLAN.md`, driven through simulated phones.

use std::{collections::BTreeMap, str::FromStr};

use server::{
    catalog::{self, CatalogChange, CatalogError, Product},
    sync::{Action, Change, Conflict, Item, Op, Place, Quantity, Request, Response, sync},
};
use sqlx::{SqlitePool, sqlite::SqliteConnectOptions};

async fn server() -> SqlitePool {
    server::open(SqliteConnectOptions::from_str("sqlite::memory:").unwrap())
        .await
        .unwrap()
}

/// What logging in records. Does nothing for a phone already known.
async fn register(db: &SqlitePool, device: &str, user: &str) {
    sqlx::query("INSERT OR IGNORE INTO users (id, name, is_admin) VALUES (?1, ?1, 0)")
        .bind(user)
        .execute(db)
        .await
        .unwrap();
    sqlx::query(
        "INSERT OR IGNORE INTO devices (id, user_id, name, token_hash) VALUES (?1, ?2, ?1, ?1)",
    )
    .bind(device)
    .bind(user)
    .execute(db)
    .await
    .unwrap();
}

/// What the app will do: show its own changes at once, queue them, merge what the server returns.
struct Phone {
    name: &'static str,
    since: i64,
    cursor: String,
    made: usize,
    items: BTreeMap<String, Item>,
    outbox: Vec<Op>,
    /// How many queued changes already went out without an answer: a retry includes them all.
    sent: usize,
    notices: Vec<Conflict>,
    aliases: BTreeMap<String, String>,
}

impl Phone {
    fn new(name: &'static str) -> Self {
        Self {
            name,
            since: 0,
            cursor: String::new(),
            made: 0,
            items: BTreeMap::new(),
            outbox: Vec::new(),
            sent: 0,
            notices: Vec::new(),
            aliases: BTreeMap::new(),
        }
    }

    fn act(&mut self, action: Action) {
        self.made += 1;
        let op = Op {
            id: format!("{}-{}", self.name, self.made),
            base_rev: self.base_rev(&action),
            action,
        };
        self.show(&op.action);
        self.outbox.push(op);
    }

    /// The line an ID stands for.
    fn line<'a>(&'a self, id: &'a str) -> &'a str {
        self.aliases.get(id).map_or(id, String::as_str)
    }

    /// As `Op::base_rev` says.
    fn base_rev(&self, new: &Action) -> i64 {
        let hidden = self.outbox.iter().filter(|op| {
            let (Some((a, field)), Some((b, queued))) = (target(new), target(&op.action)) else {
                return false;
            };
            let delete = matches!(new, Action::Delete { .. });
            // Checking off also vouches for the quantity bought.
            let bought = matches!(
                (new, &op.action),
                (
                    Action::Set {
                        change: Change::Checked(true),
                        ..
                    },
                    Action::Set {
                        change: Change::Quantity(_),
                        ..
                    }
                )
            );
            matches!(new, Action::Add { .. })
                || self.line(a) == self.line(b)
                    && (delete || bought || queued.is_none() || field == queued)
        });
        hidden.map(|op| op.base_rev).fold(self.since, i64::min)
    }

    fn show(&mut self, action: &Action) {
        match action {
            Action::Add {
                item_id,
                name,
                quantity,
                place,
                category,
            } => {
                let item = Item {
                    id: item_id.clone(),
                    name: name.clone(),
                    quantity: quantity.clone(),
                    checked: false,
                    deleted: false,
                    place: place.clone().unwrap_or_default(),
                    category: category.clone(),
                    in_basket: false,
                };
                self.items.insert(item_id.clone(), item);
            }
            Action::Set { item_id, change } => {
                let id = self.line(item_id).to_string();
                if let Some(item) = self.items.get_mut(&id) {
                    match change.clone() {
                        Change::Name(v) => item.name = v,
                        Change::Quantity(v) => item.quantity = v,
                        Change::Checked(v) => {
                            item.checked = v;
                            item.in_basket &= v;
                        }
                        Change::Place(v) => {
                            if (&item.place.store, &item.place.except) != (&v.store, &v.except) {
                                item.in_basket = false;
                            }
                            item.place = v;
                        }
                        Change::Category(v) => item.category = v,
                        Change::InBasket(v) => item.in_basket = v,
                    }
                }
            }
            Action::Delete { item_id } => {
                let id = self.line(item_id).to_string();
                self.items.remove(&id);
            }
            Action::Dismiss { conflict_id } => self.notices.retain(|n| n.id != *conflict_id),
        }
    }

    fn add(&mut self, id: &str, name: &str, amount: Option<f64>) {
        self.act(Action::Add {
            item_id: id.into(),
            name: name.into(),
            quantity: amount.map(litres),
            place: None,
            category: None,
        });
    }

    fn set(&mut self, id: &str, change: Change) {
        self.act(Action::Set {
            item_id: id.into(),
            change,
        });
    }

    fn quantity(&mut self, id: &str, amount: f64) {
        self.set(id, Change::Quantity(Some(litres(amount))));
    }

    fn check(&mut self, id: &str) {
        self.set(id, Change::Checked(true));
    }

    fn delete(&mut self, id: &str) {
        self.act(Action::Delete { item_id: id.into() });
    }

    async fn send(&self, db: &SqlitePool, count: usize) -> Response {
        register(db, self.name, self.name).await;
        let request = Request {
            since: self.since,
            cursor: self.cursor.clone(),
            ops: self.outbox[..count].to_vec(),
            resync: false,
        };
        sync(db, self.name, request).await.unwrap()
    }

    /// Sends the oldest `count` changes; the rest stay queued, as if made during the request.
    async fn sync_some(&mut self, db: &SqlitePool, count: usize) {
        let response = self.send(db, count).await;
        self.outbox.drain(..count);
        self.sent = 0;
        if response.full {
            self.items.clear();
            self.aliases.clear();
            self.outbox
                .retain(|op| !matches!(op.action, Action::Dismiss { .. }));
            for op in &mut self.outbox {
                op.base_rev = 0;
            }
        }
        for alias in response.aliases {
            self.items.remove(&alias.alias);
            self.aliases.insert(alias.alias, alias.item_id);
        }
        for item in response.items {
            if item.deleted {
                self.items.remove(&item.id);
            } else {
                self.items.insert(item.id.clone(), item);
            }
        }
        self.notices = response.conflicts;
        self.since = response.revision;
        self.cursor = response.cursor;
        for op in self.outbox.clone() {
            self.show(&op.action);
        }
    }

    async fn sync(&mut self, db: &SqlitePool) {
        self.sync_some(db, self.outbox.len()).await;
    }

    fn amount(&self, id: &str) -> Option<f64> {
        self.items[id].quantity.as_ref().map(|q| q.amount)
    }

    fn kinds(&self) -> Vec<&str> {
        self.notices.iter().map(|n| n.kind.as_str()).collect()
    }
}

/// The item a change is about and the field it sets, `None` for all of them.
fn target(action: &Action) -> Option<(&str, Option<std::mem::Discriminant<Change>>)> {
    match action {
        Action::Add { item_id, .. } | Action::Delete { item_id } => Some((item_id, None)),
        Action::Set { item_id, change } => Some((item_id, Some(std::mem::discriminant(change)))),
        Action::Dismiss { .. } => None,
    }
}

fn litres(amount: f64) -> Quantity {
    Quantity {
        amount,
        unit: Some("L".into()),
    }
}

/// Two phones that both know about "milk, 1 L".
async fn household() -> (SqlitePool, Phone, Phone) {
    let db = server().await;
    let (mut a, mut b) = (Phone::new("a"), Phone::new("b"));
    a.add("milk", "Milk", Some(1.0));
    a.sync(&db).await;
    b.sync(&db).await;
    (db, a, b)
}

/// Syncs in the given order, then once more each so both see the outcome.
async fn settle(db: &SqlitePool, first: &mut Phone, second: &mut Phone) {
    first.sync(db).await;
    second.sync(db).await;
    first.sync(db).await;
    assert_eq!(first.items, second.items);
}

/// Runs `offline` with both sync orders; `verify` gets (phones, whether `a` synced first).
async fn both_orders(offline: fn(&mut Phone, &mut Phone), verify: fn(&Phone, &Phone, bool)) {
    for a_first in [true, false] {
        let (db, mut a, mut b) = household().await;
        offline(&mut a, &mut b);
        if a_first {
            settle(&db, &mut a, &mut b).await;
        } else {
            settle(&db, &mut b, &mut a).await;
        }
        verify(&a, &b, a_first);
    }
}

#[tokio::test]
async fn different_fields_are_both_kept_without_notice() {
    both_orders(
        |a, b| {
            a.quantity("milk", 2.0);
            b.set("milk", Change::Name("Oat milk".into()));
        },
        |a, b, _| {
            assert_eq!(a.amount("milk"), Some(2.0));
            assert_eq!(a.items["milk"].name, "Oat milk");
            assert!(a.notices.is_empty() && b.notices.is_empty());
        },
    )
    .await;
}

#[tokio::test]
async fn same_value_is_no_conflict() {
    both_orders(
        |a, b| {
            a.quantity("milk", 2.0);
            b.quantity("milk", 2.0);
        },
        |a, b, _| assert!(a.notices.is_empty() && b.notices.is_empty()),
    )
    .await;
}

#[tokio::test]
async fn different_values_keep_the_first_and_ask_the_second() {
    both_orders(
        |a, b| {
            a.quantity("milk", 4.0);
            b.quantity("milk", 2.0);
        },
        |a, b, a_first| {
            let (first, second, kept) = if a_first { (a, b, 4.0) } else { (b, a, 2.0) };
            assert_eq!(first.amount("milk"), Some(kept));
            assert!(first.notices.is_empty());
            assert_eq!(second.kinds(), ["quantity"]);
            assert_eq!(second.notices[0].by.as_deref(), Some(first.name));
        },
    )
    .await;
}

#[tokio::test]
async fn edit_beats_delete_and_the_deleter_is_asked() {
    both_orders(
        |a, b| {
            a.quantity("milk", 4.0);
            b.delete("milk");
        },
        |a, b, _| {
            assert_eq!(a.amount("milk"), Some(4.0));
            assert!(a.notices.is_empty());
            assert_eq!(b.kinds(), ["delete"]);
        },
    )
    .await;
    both_orders(
        |a, b| {
            a.check("milk");
            b.delete("milk");
        },
        |a, b, _| {
            assert!(a.items["milk"].checked);
            assert_eq!(b.kinds(), ["delete"]);
        },
    )
    .await;
}

#[tokio::test]
async fn the_same_item_added_twice_becomes_one_line() {
    for (theirs, notices) in [(Some(2.0), 0), (Some(3.0), 1), (None, 0)] {
        for a_first in [true, false] {
            let (db, mut a, mut b) = household().await;
            a.add("a-eggs", "Eggs", Some(2.0));
            b.add("b-eggs", " eggs ", theirs);
            if a_first {
                settle(&db, &mut a, &mut b).await;
            } else {
                settle(&db, &mut b, &mut a).await;
            }
            assert_eq!(a.items.len(), 2, "milk and one line of eggs");
            assert_eq!(a.notices.len() + b.notices.len(), notices);
        }
    }
}

#[tokio::test]
async fn adding_a_visible_item_merges_and_takes_the_new_quantity() {
    let (db, mut a, mut b) = household().await;
    b.add("b-milk", "milk", Some(3.0));
    settle(&db, &mut b, &mut a).await;
    assert_eq!((a.items.len(), a.amount("milk")), (1, Some(3.0)));
    b.add("b-milk-2", "Milk", None);
    settle(&db, &mut b, &mut a).await;
    assert_eq!((a.items.len(), a.amount("milk")), (1, Some(3.0)));
    assert!(a.notices.is_empty() && b.notices.is_empty());
}

#[tokio::test]
async fn adding_a_bought_item_puts_it_back_on_the_list() {
    let (db, mut a, mut b) = household().await;
    a.check("milk");
    settle(&db, &mut a, &mut b).await;
    b.add("b-milk", "Milk", None);
    settle(&db, &mut b, &mut a).await;
    assert_eq!(a.items.len(), 1);
    assert!(!a.items["milk"].checked);
    assert_eq!(a.amount("milk"), None, "the bought 1 L is not carried over");
}

#[tokio::test]
async fn an_add_made_before_seeing_the_purchase_stays_bought() {
    both_orders(
        |a, b| {
            a.check("milk");
            b.add("b-milk", "Milk", None);
        },
        |a, _, _| assert!(a.items.len() == 1 && a.items["milk"].checked),
    )
    .await;
}

#[tokio::test]
async fn later_changes_to_either_combined_line_apply_to_it() {
    let (db, mut a, mut b) = household().await;
    a.add("a-eggs", "Eggs", Some(2.0));
    b.add("b-eggs", "Eggs", Some(3.0));
    b.quantity("b-eggs", 5.0);
    b.check("b-eggs");
    settle(&db, &mut a, &mut b).await;
    assert!(a.items["a-eggs"].checked);
    // The queued quantity loses to the first one. Buying closes that choice, and tells the
    // buyer the quantity they had not seen.
    assert_eq!(a.amount("a-eggs"), Some(2.0));
    assert_eq!(b.kinds(), ["bought_quantity"]);
    assert_eq!(b.notices[0].theirs["amount"], 2.0);
}

#[tokio::test]
async fn a_new_quantity_on_a_bought_item_is_reported_to_the_buyer() {
    both_orders(
        |a, b| {
            a.check("milk");
            b.quantity("milk", 3.0);
        },
        |a, b, _| {
            assert!(a.items["milk"].checked);
            assert_eq!(a.amount("milk"), Some(3.0));
            assert_eq!(a.kinds(), ["bought_quantity"]);
            assert!(b.notices.is_empty());
        },
    )
    .await;
}

#[tokio::test]
async fn a_chain_of_offline_edits_gives_one_notice_with_the_final_value() {
    let (db, mut a, mut b) = household().await;
    a.quantity("milk", 4.0);
    b.quantity("milk", 2.0);
    b.quantity("milk", 3.0);
    settle(&db, &mut a, &mut b).await;
    assert_eq!(b.kinds(), ["quantity"]);
    assert_eq!(b.notices[0].theirs["amount"], 3.0);

    // Alone, a chain never conflicts with itself.
    b.quantity("milk", 5.0);
    b.quantity("milk", 6.0);
    b.sync(&db).await;
    assert_eq!(b.amount("milk"), Some(6.0));
    assert!(b.notices.is_empty(), "a newer choice closes the old one");
}

#[tokio::test]
async fn a_change_sent_twice_applies_once() {
    let (db, mut a, mut b) = household().await;
    a.quantity("milk", 4.0);
    a.add("eggs", "Eggs", None);
    a.send(&db, 2).await; // the response is lost
    b.sync(&db).await;
    b.quantity("milk", 2.0);
    b.sync(&db).await;
    a.sync(&db).await;
    assert_eq!(
        a.amount("milk"),
        Some(2.0),
        "the resend undid a later change"
    );
    assert_eq!(a.items.len(), 2);
    assert!(a.notices.is_empty());
}

#[tokio::test]
async fn ignored_notices_keep_the_first_value_until_the_item_is_bought() {
    let (db, mut a, mut b) = household().await;
    a.quantity("milk", 4.0);
    b.quantity("milk", 2.0);
    settle(&db, &mut a, &mut b).await;
    b.sync(&db).await;
    assert_eq!((b.amount("milk"), b.notices.len()), (Some(4.0), 1));
    a.check("milk");
    a.sync(&db).await;
    b.sync(&db).await;
    assert!(b.notices.is_empty());
}

#[tokio::test]
async fn a_notice_shows_on_all_of_a_persons_phones() {
    let (db, mut a, mut b) = household().await;
    register(&db, "tablet", "b").await;
    let mut tablet = Phone::new("tablet");
    a.quantity("milk", 4.0);
    b.quantity("milk", 2.0);
    settle(&db, &mut a, &mut b).await;
    tablet.sync(&db).await;
    assert_eq!(tablet.kinds(), ["quantity"]);
    tablet.act(Action::Dismiss {
        conflict_id: tablet.notices[0].id,
    });
    tablet.sync(&db).await;
    b.sync(&db).await;
    assert!(b.notices.is_empty());
}

#[tokio::test]
async fn a_dismissed_notice_stays_closed() {
    let (db, mut a, mut b) = household().await;
    a.quantity("milk", 4.0);
    b.quantity("milk", 2.0);
    settle(&db, &mut a, &mut b).await;
    b.act(Action::Dismiss {
        conflict_id: b.notices[0].id,
    });
    b.sync(&db).await;
    assert!(b.notices.is_empty());
}

#[tokio::test]
async fn a_refused_delete_returns_the_item_even_if_the_phone_synced_in_between() {
    let (db, mut a, mut b) = household().await;
    a.quantity("milk", 4.0);
    a.sync(&db).await;
    b.delete("milk"); // made before seeing 4 L
    let queued = b.outbox.remove(0);
    b.sync(&db).await;
    b.outbox.push(queued);
    b.show(&Action::Delete {
        item_id: "milk".into(),
    });
    b.sync(&db).await;
    assert_eq!(b.amount("milk"), Some(4.0));
}

#[tokio::test]
async fn answering_a_notice_that_changed_meanwhile_keeps_it() {
    let (db, mut a, mut b) = household().await;
    a.quantity("milk", 4.0);
    b.quantity("milk", 2.0);
    settle(&db, &mut a, &mut b).await;
    b.sync(&db).await;
    let seen = b.notices[0].id;
    b.quantity("milk", 2.0); // "Use 2 L"
    b.act(Action::Dismiss { conflict_id: seen });
    a.quantity("milk", 5.0);
    a.sync(&db).await;
    b.sync(&db).await;
    assert_eq!((b.amount("milk"), b.kinds()), (Some(5.0), vec!["quantity"]));
}

#[tokio::test]
async fn a_later_purchase_does_not_hide_a_refused_delete() {
    both_orders(
        |a, b| {
            a.delete("milk");
            b.quantity("milk", 3.0);
            b.check("milk");
        },
        |a, b, _| {
            assert!(b.items["milk"].checked);
            assert_eq!(a.kinds(), ["delete"]);
        },
    )
    .await;
}

#[tokio::test]
async fn delete_and_add_again_against_an_edit_leaves_one_line() {
    both_orders(
        |a, b| {
            a.delete("milk");
            a.add("milk-2", "Milk", Some(2.0));
            b.quantity("milk", 3.0);
        },
        |a, _, _| assert_eq!(a.items.len(), 1),
    )
    .await;
}

#[tokio::test]
async fn an_add_merged_into_a_purchase_it_had_not_seen_is_reported() {
    both_orders(
        |a, b| {
            a.check("milk");
            b.add("b-milk", "Milk", None);
        },
        |a, b, _| {
            assert!(a.notices.is_empty());
            assert_eq!(b.kinds(), ["checked"]);
        },
    )
    .await;
}

#[tokio::test]
async fn a_restored_backup_replaces_what_phones_hold() {
    let dir = std::env::temp_dir().join(format!("atable-restore-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = |name| SqliteConnectOptions::new().filename(dir.join(name));
    let db = server::open(file("live.db")).await.unwrap();
    let (mut a, mut b) = (Phone::new("a"), Phone::new("b"));
    a.add("milk", "Milk", Some(1.0));
    a.sync(&db).await;
    sqlx::query("VACUUM INTO ?")
        .bind(dir.join("backup.db").to_str().unwrap())
        .execute(&db)
        .await
        .unwrap();
    a.quantity("milk", 7.0);
    a.add("eggs", "Eggs", None);
    a.sync(&db).await;
    b.sync(&db).await;

    let restored = server::open(file("backup.db")).await.unwrap();
    // The restored server moves past the revision the phones saw before they reconnect.
    let mut c = Phone::new("c");
    for id in ["bread", "jam", "tea"] {
        c.add(id, id, None);
    }
    c.sync(&restored).await;
    a.sync(&restored).await;
    b.sync(&restored).await;
    assert_eq!(a.items, b.items);
    assert_eq!(a.amount("milk"), Some(1.0));
    assert!(!a.items.contains_key("eggs") && a.items.contains_key("bread"));
    db.close().await;
    restored.close().await;
    std::fs::remove_dir_all(dir).unwrap();
}

#[tokio::test]
async fn a_change_queued_during_the_resync_after_a_restore_overwrites_nothing() {
    let dir = std::env::temp_dir().join(format!("atable-resync-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = |name| SqliteConnectOptions::new().filename(dir.join(name));
    let db = server::open(file("live.db")).await.unwrap();
    let (mut a, mut b) = (Phone::new("a"), Phone::new("b"));
    a.add("milk", "Milk", Some(1.0));
    a.sync(&db).await;
    sqlx::query("VACUUM INTO ?")
        .bind(dir.join("backup.db").to_str().unwrap())
        .execute(&db)
        .await
        .unwrap();
    for amount in [2.0, 3.0, 4.0] {
        a.quantity("milk", amount);
        a.sync(&db).await;
    }

    let restored = server::open(file("backup.db")).await.unwrap();
    b.sync(&restored).await;
    b.quantity("milk", 50.0);
    b.sync(&restored).await;
    a.quantity("milk", 99.0);
    a.sync_some(&restored, 0).await; // made while the full list was on its way
    a.sync(&restored).await;
    assert_eq!(
        (a.amount("milk"), a.kinds()),
        (Some(50.0), vec!["quantity"])
    );
    db.close().await;
    restored.close().await;
    std::fs::remove_dir_all(dir).unwrap();
}

#[tokio::test]
async fn whoever_added_an_item_is_told_it_was_bought_without_them() {
    both_orders(
        |a, b| {
            a.add("a-eggs", "Eggs", None);
            b.add("b-eggs", "Eggs", None);
            b.check("b-eggs");
        },
        |a, _, _| assert_eq!(a.kinds(), ["checked"]),
    )
    .await;
}

#[tokio::test]
async fn a_value_hidden_by_a_queued_change_is_not_overwritten() {
    for delete in [false, true] {
        let (db, mut a, mut b) = household().await;
        a.quantity("milk", 4.0);
        a.sync(&db).await;
        b.quantity("milk", 2.0);
        // 4 L arrives while 2 L is still queued, so the screen never shows it.
        b.sync_some(&db, 0).await;
        if delete {
            b.delete("milk");
        } else {
            b.quantity("milk", 3.0);
        }
        b.sync(&db).await;
        assert_eq!(b.amount("milk"), Some(4.0));
        let mut kinds = b.kinds();
        kinds.sort();
        if delete {
            assert_eq!(kinds, ["delete", "quantity"]);
        } else {
            assert_eq!(kinds, ["quantity"]);
        }
    }
}

#[tokio::test]
async fn removing_an_accidental_duplicate_keeps_the_original() {
    let (db, _, mut b) = household().await;
    b.add("milk2", "Milk", None);
    b.delete("milk2");
    b.sync(&db).await;
    assert_eq!(b.amount("milk"), Some(1.0));
    assert_eq!(b.kinds(), ["delete"]);
}

#[tokio::test]
async fn a_delete_against_adding_it_again_asks_the_deleter_in_either_order() {
    both_orders(
        |a, b| {
            a.delete("milk");
            b.add("milk2", "Milk", None);
        },
        |a, _, _| {
            assert_eq!(a.items.len(), 1);
            assert_eq!(a.kinds(), ["delete"]);
        },
    )
    .await;
}

#[tokio::test]
async fn a_buyer_who_never_saw_the_new_quantity_is_told() {
    let (db, mut a, mut b) = household().await;
    a.quantity("milk", 4.0);
    a.sync(&db).await;
    b.quantity("milk", 2.0);
    b.sync_some(&db, 0).await;
    b.check("milk");
    b.sync(&db).await;
    assert_eq!(b.amount("milk"), Some(4.0));
    assert_eq!(b.kinds(), ["bought_quantity"]);
}

#[tokio::test]
async fn deleting_what_was_deleted_and_added_again_asks_in_either_order() {
    both_orders(
        |a, b| {
            a.delete("milk");
            a.add("milk2", "Milk", None);
            b.delete("milk");
        },
        |a, b, _| {
            assert_eq!(a.items.len(), 1);
            assert_eq!(b.kinds(), ["delete"]);
        },
    )
    .await;
}

#[tokio::test]
async fn everyone_who_deleted_an_edited_item_is_asked() {
    for editor_first in [false, true] {
        let (db, mut a, mut b) = household().await;
        let mut c = Phone::new("c");
        c.sync(&db).await;
        a.delete("milk");
        b.delete("milk");
        c.quantity("milk", 2.0);
        if editor_first {
            c.sync(&db).await;
        }
        a.sync(&db).await;
        b.sync(&db).await;
        c.sync(&db).await;
        a.sync(&db).await;
        b.sync(&db).await;
        assert_eq!(a.kinds(), ["delete"]);
        assert_eq!(b.kinds(), ["delete"]);
        assert_eq!(c.items.len(), 1);
    }
}

#[tokio::test]
async fn removing_the_older_of_two_duplicate_lines_keeps_the_item() {
    for bought in [false, true] {
        let (db, _, mut b) = household().await;
        if bought {
            b.check("milk");
            b.sync(&db).await;
        }
        b.add("milk2", "Milk", Some(2.0));
        b.delete("milk");
        b.sync(&db).await;
        assert_eq!(b.items.len(), 1);
        assert_eq!(b.amount("milk"), Some(2.0));
        assert_eq!(b.kinds(), ["delete"]);
    }
}

#[tokio::test]
async fn adding_again_does_not_overwrite_a_quantity_never_shown() {
    let (db, mut a, mut b) = household().await;
    a.quantity("milk", 4.0);
    a.sync(&db).await;
    b.quantity("milk", 2.0);
    b.sync_some(&db, 0).await;
    b.add("milk2", "Milk", Some(3.0));
    b.sync(&db).await;
    assert_eq!(b.amount("milk"), Some(4.0));
    assert_eq!(b.kinds(), ["quantity"]);
}

#[tokio::test]
async fn adding_again_after_a_delete_respects_what_was_never_shown() {
    for bought in [false, true] {
        let (db, mut a, mut b) = household().await;
        if bought {
            a.check("milk");
        } else {
            a.quantity("milk", 4.0);
        }
        a.sync(&db).await;
        b.delete("milk");
        b.sync_some(&db, 0).await;
        b.add("milk2", "Milk", Some(3.0));
        b.sync(&db).await;
        a.sync(&db).await;
        if bought {
            assert!(b.items["milk"].checked);
            assert!(b.kinds().contains(&"checked"));
        } else {
            assert_eq!(b.amount("milk"), Some(4.0));
            assert!(b.kinds().contains(&"quantity"));
        }
    }
}

#[tokio::test]
async fn random_offline_edits_leave_every_phone_with_the_same_list() {
    for seed in 1..=300u64 {
        let db = server().await;
        let mut phones = [Phone::new("a"), Phone::new("b"), Phone::new("c")];
        let mut state = seed;
        let mut roll = move |n: usize| {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1);
            (state >> 33) as usize % n
        };
        for step in 0..60 {
            let phone = &mut phones[roll(3)];
            let ids: Vec<String> = phone.items.keys().cloned().collect();
            let choice = if ids.is_empty() { 0 } else { roll(12) };
            let id = ids.get(roll(ids.len().max(1))).cloned().unwrap_or_default();
            match choice {
                0 => {
                    let name = ["Milk", "Eggs", "Bread", "lait"][roll(4)];
                    let amount = [None, Some(1.0), Some(2.0)][roll(3)];
                    phone.add(&format!("{}-{step}", phone.name), name, amount);
                }
                1 => phone.quantity(&id, roll(3) as f64),
                7 => {
                    let change = match roll(4) {
                        0 => Change::Place(at(["lufa", "iga"][roll(2)])),
                        1 => Change::Place(Place::default()),
                        2 => Change::InBasket(roll(2) == 0),
                        _ => Change::Category([None, Some("dairy".to_string())][roll(2)].clone()),
                    };
                    phone.set(&id, change);
                }
                2 => phone.set(&id, Change::Checked(roll(2) == 0)),
                3 => phone.set(&id, Change::Name(["Milk", "Eggs"][roll(2)].into())),
                4 => phone.delete(&id),
                8 => {
                    let mut all = products(&db).await;
                    if all.is_empty() {
                        continue;
                    }
                    let mut one = all.swap_remove(roll(all.len()));
                    let edit = match (roll(4), all.first()) {
                        (0, Some(other)) => CatalogChange::ProductMerge {
                            from: one.id,
                            into: other.id.clone(),
                        },
                        (1, _) => CatalogChange::ProductDelete { id: one.id },
                        (2, _) => {
                            one.name = ["Milk", "lait", "Oats"][roll(3)].into();
                            edit(one)
                        }
                        _ => {
                            one.aliases = vec![["lait", "Eggs"][roll(2)].into()];
                            edit(one)
                        }
                    };
                    // Refused when the name is taken.
                    let _ = change(&db, edit).await;
                }
                6 => {
                    if let Some(notice) = phone.notices.first() {
                        let conflict_id = notice.id;
                        phone.act(Action::Dismiss { conflict_id });
                    }
                }
                5 => {
                    // The response is lost.
                    phone.sent += roll(phone.outbox.len() - phone.sent + 1);
                    phone.send(&db, phone.sent).await;
                }
                _ => {
                    let count = phone.sent + roll(phone.outbox.len() - phone.sent + 1);
                    phone.sync_some(&db, count).await;
                }
            }
        }
        for phone in &mut phones {
            phone.sync(&db).await;
        }
        let mut fresh = Phone::new("fresh");
        fresh.sync(&db).await;
        for phone in &mut phones {
            phone.sync(&db).await;
            assert_eq!(
                phone.items, fresh.items,
                "seed {seed}, phone {}",
                phone.name
            );
        }
    }
}

fn at(store: &str) -> Place {
    Place {
        store: Some(store.into()),
        ..Place::default()
    }
}

/// The catalog as a phone joining now receives it.
async fn products(db: &SqlitePool) -> Vec<Product> {
    let response = Phone::new("new").send(db, 0).await;
    response
        .products
        .into_iter()
        .filter(|p| !p.deleted)
        .collect()
}

async fn product(db: &SqlitePool, name: &str) -> Product {
    let all = products(db).await;
    all.into_iter().find(|p| p.name == name).unwrap()
}

async fn change(db: &SqlitePool, change: CatalogChange) -> Result<(), CatalogError> {
    register(db, "a", "a").await;
    catalog::change(db, "a", change).await
}

fn edit(product: Product) -> CatalogChange {
    CatalogChange::Product {
        id: product.id,
        name: product.name,
        aliases: product.aliases,
        place: product.place,
        category: product.category,
    }
}

#[tokio::test]
async fn the_usual_store_and_category_are_remembered() {
    let (db, mut a, _) = household().await;
    a.set("milk", Change::Place(at("iga")));
    a.set("milk", Change::Category(Some("dairy".into())));
    a.sync(&db).await;
    a.delete("milk");
    a.add("milk2", "milk", None);
    a.sync(&db).await;
    let line = &a.items["milk2"];
    assert_eq!(line.place, at("iga"));
    assert_eq!(line.category.as_deref(), Some("dairy"));
}

#[tokio::test]
async fn needing_it_sooner_is_for_one_purchase_only() {
    let (db, mut a, _) = household().await;
    a.set("milk", Change::Place(at("lufa")));
    a.set("milk", Change::InBasket(true));
    a.sync(&db).await;
    let sooner = Place {
        except: Some("lufa".into()),
        once: true,
        store: None,
    };
    a.set("milk", Change::Place(sooner.clone()));
    a.sync(&db).await;
    assert_eq!(
        (&a.items["milk"].place, a.items["milk"].in_basket),
        (&sooner, false)
    );
    a.check("milk");
    a.sync(&db).await;
    a.add("milk2", "Milk", None);
    a.sync(&db).await;
    assert_eq!(a.items["milk"].place, at("lufa"));
    assert!(!a.items["milk"].checked);
}

#[tokio::test]
async fn two_different_stores_keep_the_first_and_ask_the_second() {
    both_orders(
        |a, b| {
            a.set("milk", Change::Place(at("iga")));
            b.set("milk", Change::Place(at("lufa")));
        },
        |a, b, a_first| {
            let (first, second, kept) = if a_first {
                (a, b, "iga")
            } else {
                (b, a, "lufa")
            };
            assert_eq!(first.items["milk"].place, at(kept));
            assert!(first.notices.is_empty());
            assert_eq!(second.kinds(), ["place"]);
            assert_eq!(second.notices[0].by.as_deref(), Some(first.name));
        },
    )
    .await;
}

#[tokio::test]
async fn purchases_are_counted_once_a_day() {
    let (db, mut a, _) = household().await;
    for checked in [true, false, true] {
        a.set("milk", Change::Checked(checked));
        a.sync(&db).await;
    }
    assert_eq!(product(&db, "Milk").await.purchases, 1);
}

#[tokio::test]
async fn an_alias_finds_the_product_and_its_line() {
    let db = server().await;
    let mut a = Phone::new("a");
    a.add("lait", "Lait", None);
    a.sync(&db).await;
    let mut lait = product(&db, "Lait").await;
    lait.aliases = vec!["milk".into(), " LAIT ".into()];
    change(&db, edit(lait)).await.unwrap();
    assert_eq!(product(&db, "Lait").await.aliases, ["milk"]);
    a.add("m", "Milk", Some(2.0));
    a.sync(&db).await;
    assert_eq!(a.items.len(), 1);
    assert_eq!(
        (a.items["lait"].name.as_str(), a.amount("lait")),
        ("Lait", Some(2.0))
    );

    a.add("bread", "Pain", None);
    a.sync(&db).await;
    let mut pain = product(&db, "Pain").await;
    pain.name = "Milk".into();
    let taken = change(&db, edit(pain)).await;
    assert!(matches!(taken, Err(CatalogError::NameTaken)));
}

#[tokio::test]
async fn merging_products_renames_their_lines_and_keeps_the_old_name() {
    let db = server().await;
    let (mut a, mut b) = (Phone::new("a"), Phone::new("b"));
    a.add("x", "Tomate", None);
    a.set("x", Change::Place(at("iga")));
    a.add("y", "Tomates", None);
    a.sync(&db).await;
    b.sync(&db).await;
    let (from, into) = (
        product(&db, "Tomate").await.id,
        product(&db, "Tomates").await.id,
    );
    change(&db, CatalogChange::ProductMerge { from, into })
        .await
        .unwrap();
    let merged = product(&db, "Tomates").await;
    assert_eq!(merged.aliases, ["Tomate"]);
    assert_eq!(merged.place, at("iga"));
    assert_eq!(products(&db).await.len(), 1);
    b.sync(&db).await;
    assert_eq!(b.items["x"].name, "Tomates");
}

/// What the released 0.2.0 app sends: no place, category or `resync`.
#[tokio::test]
async fn changes_queued_by_an_older_app_still_apply() {
    let request: Request = serde_json::from_value(serde_json::json!({"since": 0, "ops": [
        {"id": "1", "base_rev": 0, "type": "add", "item_id": "m", "name": "Milk", "quantity": null},
        {"id": "2", "base_rev": 0, "type": "set", "item_id": "m", "field": "checked",
         "value": true},
    ]}))
    .unwrap();
    let db = server().await;
    register(&db, "old", "old").await;
    let response = sync(&db, "old", request).await.unwrap();
    assert!(response.items[0].checked);
}

#[tokio::test]
async fn an_order_mark_and_a_move_to_another_store_ask_whoever_ordered() {
    for a_first in [true, false] {
        let (db, mut a, mut b) = household().await;
        a.set("milk", Change::Place(at("lufa")));
        settle(&db, &mut a, &mut b).await;
        a.set("milk", Change::InBasket(true));
        b.set("milk", Change::Place(at("iga")));
        if a_first {
            settle(&db, &mut a, &mut b).await;
        } else {
            settle(&db, &mut b, &mut a).await;
        }
        a.sync(&db).await;
        assert!(!a.items["milk"].in_basket);
        assert_eq!(a.kinds(), ["in_basket"]);
        assert_eq!(a.notices[0].theirs, serde_json::json!(true));
        assert!(b.notices.is_empty());
    }
}

#[tokio::test]
async fn the_same_store_just_this_time_or_not_is_no_conflict() {
    both_orders(
        |a, b| {
            let once = Place {
                once: true,
                ..at("iga")
            };
            a.set("milk", Change::Place(once));
            b.set("milk", Change::Place(at("iga")));
        },
        |a, b, _| assert!(a.notices.is_empty() && b.notices.is_empty()),
    )
    .await;
}

#[tokio::test]
async fn a_line_under_an_alias_is_not_added_twice() {
    let (db, mut a, _) = household().await;
    let mut milk = product(&db, "Milk").await;
    milk.aliases = vec!["lait".into()];
    change(&db, edit(milk)).await.unwrap();
    a.set("milk", Change::Name("lait".into()));
    a.sync(&db).await;
    a.add("again", "Lait", None);
    a.sync(&db).await;
    assert_eq!(a.items.len(), 1);
}

#[tokio::test]
async fn a_renamed_line_keeps_its_store_and_category() {
    let (db, mut a, _) = household().await;
    a.set("milk", Change::Place(at("lufa")));
    a.set("milk", Change::Category(Some("dairy".into())));
    a.set("milk", Change::Name("Oat milk".into()));
    a.sync(&db).await;
    let oat = product(&db, "Oat milk").await;
    assert_eq!(
        (oat.place, oat.category.as_deref()),
        (at("lufa"), Some("dairy"))
    );
}

#[tokio::test]
async fn unticking_over_an_unseen_order_mark_asks_whoever_ordered() {
    for a_first in [true, false] {
        let (db, mut a, mut b) = household().await;
        a.set("milk", Change::InBasket(true));
        b.check("milk");
        b.set("milk", Change::Checked(false));
        if a_first {
            settle(&db, &mut a, &mut b).await;
        } else {
            settle(&db, &mut b, &mut a).await;
        }
        a.sync(&db).await;
        assert!(!a.items["milk"].in_basket);
        assert_eq!(a.kinds(), ["in_basket"]);
        assert!(b.notices.is_empty());
    }
}
