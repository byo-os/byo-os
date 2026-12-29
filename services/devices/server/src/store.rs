//! What the server keeps, in SQLite. All times are in seconds since 1970.

use std::path::Path;

use byo_link::account::{Log, State};
use byo_link::keys::DeviceKeys;
use byo_link::{AccountId, BoxId, TransportId};
use rusqlite::{Connection, OptionalExtension, Result, Row, params};

use crate::api::{Message, Patience, Shorter};

/// How long messages wait
pub const KEPT: i64 = 30 * 86_400;
/// How many messages, and how many bytes of them, a device can have, and one sender can have there
const MESSAGES: i64 = 10_000;
const BYTES: i64 = 64 << 20;
const FROM_ONE: i64 = 2_000;
const BYTES_FROM_ONE: i64 = 16 << 20;
/// How many devices of others an account can bring
pub const GUESTS: usize = 2_000;
const DAY: i64 = 86_400;
/// How long nobody can ask again after a no
const AFTER_NO: i64 = 14 * 86_400;
/// How long the piece can be fetched
const OPEN: i64 = 14 * 86_400;
/// How many names of accounts that don't exist are remembered
const NOBODIES: i64 = 100_000;

const TABLES: &str = "
CREATE TABLE IF NOT EXISTS own (id INTEGER PRIMARY KEY CHECK (id = 1), keys BLOB NOT NULL);
CREATE TABLE IF NOT EXISTS account (id BLOB PRIMARY KEY, log BLOB NOT NULL, recovery BLOB NOT NULL, name TEXT UNIQUE,
    piece BLOB, changed INTEGER NOT NULL, seen INTEGER NOT NULL DEFAULT 0) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS account_recovery ON account (recovery);
CREATE TABLE IF NOT EXISTS device (key BLOB PRIMARY KEY, account BLOB NOT NULL) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS device_account ON device (account);
CREATE TABLE IF NOT EXISTS guest (key BLOB NOT NULL, account BLOB NOT NULL, PRIMARY KEY (key, account)) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS guest_account ON guest (account);
CREATE TABLE IF NOT EXISTS mail (number INTEGER PRIMARY KEY AUTOINCREMENT, receiver BLOB NOT NULL, sender BLOB NOT NULL,
    data BLOB NOT NULL, time INTEGER NOT NULL);
CREATE INDEX IF NOT EXISTS mail_receiver ON mail (receiver, number);
CREATE TABLE IF NOT EXISTS asking (account BLOB PRIMARY KEY, asker BLOB NOT NULL, message BLOB NOT NULL, name TEXT NOT NULL,
    until INTEGER NOT NULL, refused INTEGER, signed_in INTEGER NOT NULL DEFAULT 0) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS ticket (word TEXT PRIMARY KEY, time INTEGER NOT NULL) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS prekeys (device BLOB PRIMARY KEY, data BLOB NOT NULL) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS password (account BLOB PRIMARY KEY, email TEXT NOT NULL, how TEXT NOT NULL, hash BLOB NOT NULL,
    sealed BLOB NOT NULL, tries INTEGER NOT NULL DEFAULT 0) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS code (account BLOB PRIMARY KEY, code TEXT NOT NULL, asker BLOB NOT NULL, message BLOB NOT NULL,
    until INTEGER NOT NULL, tries INTEGER NOT NULL DEFAULT 0) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS former (key BLOB NOT NULL, account BLOB NOT NULL, PRIMARY KEY (key, account)) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS gone (account BLOB PRIMARY KEY, time INTEGER NOT NULL) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS nobody (name TEXT PRIMARY KEY, how TEXT NOT NULL, time INTEGER NOT NULL) WITHOUT ROWID;
";

/// What later versions have added to `account`: how many days its devices have to say no, a shorter time that doesn't count yet and from when
/// it does, the era that the account is in, and since when.
const ADDED: [(&str, &str); 5] = [
    ("wait", "INTEGER NOT NULL DEFAULT 3"),
    ("next_wait", "INTEGER"),
    ("next_from", "INTEGER"),
    ("era", "BLOB"),
    ("era_since", "INTEGER NOT NULL DEFAULT 0"),
];

pub struct Store(Connection);

/// Someone who wants a piece
#[derive(Debug, Clone, PartialEq)]
pub struct Asking {
    pub asker: TransportId,
    pub message: Vec<u8>,
    pub name: String,
    pub until: i64,
    pub refused: Option<i64>,
    /// With the password, so both pieces are for it
    pub is_signed_in: bool,
}

/// What the server has of a password
#[derive(Clone)]
pub struct Password {
    pub email: String,
    /// JSON
    pub how: String,
    /// Of the half that is for signing in
    pub hash: [u8; 32],
    pub sealed: Vec<u8>,
    /// Wrong ones since the last right one
    pub tries: i64,
}

/// The one in an email
#[derive(Clone)]
pub struct Code {
    pub code: String,
    pub asker: TransportId,
    pub message: Vec<u8>,
    pub until: i64,
    pub tries: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Asked {
    /// Until when there is no answer
    Wait(i64),
    /// The devices had their time.
    Ready,
    /// They have refused, or someone else asks already.
    No,
}

/// How much there is, for `status`
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub accounts: i64,
    pub devices: i64,
    pub messages: i64,
    pub bytes: i64,
}

fn key(row: &Row, at: usize) -> Result<[u8; 32]> {
    row.get::<_, [u8; 32]>(at)
}

impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        Self::set_up(Connection::open(path)?)
    }

    pub fn in_memory() -> Result<Self> {
        Self::set_up(Connection::open_in_memory()?)
    }

    fn set_up(db: Connection) -> Result<Self> {
        db.busy_timeout(std::time::Duration::from_secs(10))?;
        db.query_row("PRAGMA journal_mode = WAL", [], |_| Ok(()))?;
        db.execute_batch("PRAGMA foreign_keys = ON; PRAGMA secure_delete = ON;")?;
        db.execute_batch(TABLES)?;
        for (name, kind) in ADDED {
            let sql = "SELECT EXISTS (SELECT 1 FROM pragma_table_info('account') WHERE name = ?1)";
            if !db.query_row(sql, [name], |r| r.get::<_, bool>(0))? {
                db.execute_batch(&format!("ALTER TABLE account ADD COLUMN {name} {kind}"))?;
            }
        }
        Ok(Self(db))
    }

    /// The keys of the server itself, which it makes the first time
    pub fn keys(&self) -> Result<DeviceKeys, String> {
        let old = self
            .0
            .query_row("SELECT keys FROM own", [], |r| r.get::<_, Vec<u8>>(0))
            .optional()
            .map_err(|e| e.to_string())?;
        if let Some(old) = old {
            return DeviceKeys::from_bytes(&old).map_err(|e| e.to_string());
        }
        let new = DeviceKeys::generate();
        let bytes = new.to_bytes();
        let stored = self
            .0
            .execute("INSERT INTO own (id, keys) VALUES (1, ?1)", [&bytes[..]]);
        stored.map_err(|e| e.to_string())?;
        Ok(new)
    }

    /// Copy everything into a new file, also while the server runs.
    pub fn backup(&self, path: &str) -> Result<()> {
        self.0.execute("VACUUM INTO ?1", [path]).map(drop)
    }

    pub fn check(&self) -> Result<String> {
        self.0.query_row("PRAGMA integrity_check", [], |r| r.get(0))
    }

    pub fn counts(&self) -> Result<Counts> {
        let one = |sql: &str| self.0.query_row(sql, [], |r| r.get::<_, i64>(0));
        Ok(Counts {
            accounts: one("SELECT count(*) FROM account")?,
            devices: one("SELECT count(*) FROM device")?,
            messages: one("SELECT count(*) FROM mail")?,
            bytes: one("SELECT coalesce(sum(length(data)), 0) FROM mail")?,
        })
    }

    // -- Accounts ----------------------------------------------------------------------------------

    pub fn log(&self, account: &AccountId) -> Result<Option<Vec<u8>>> {
        let sql = "SELECT log FROM account WHERE id = ?1";
        self.0.query_row(sql, [account.0], |r| r.get(0)).optional()
    }

    pub fn log_by_recovery(&self, key: &BoxId) -> Result<Option<Vec<u8>>> {
        let sql = "SELECT log FROM account WHERE recovery = ?1 LIMIT 1";
        self.0.query_row(sql, [key.0], |r| r.get(0)).optional()
    }

    /// `removed` are those that were in the account until now, and that someone has thrown out.
    pub fn put(&mut self, log: &Log, removed: &[TransportId], now: i64) -> Result<()> {
        let account = log.account();
        let state: &State = log.state();
        let recovery = state.recovery.box_key.id();
        let transaction = self.0.transaction()?;
        transaction.execute(
            // What someone has chosen before others have lost everything doesn't begin to count after that.
            "INSERT INTO account (id, log, recovery, changed, era, era_since) VALUES (?1, ?2, ?3, ?4, ?5, ?4)
             ON CONFLICT (id) DO UPDATE SET log = ?2, recovery = ?3, changed = ?4, era = ?5,
                 era_since = CASE WHEN era IS NULL OR era = ?5 THEN era_since ELSE ?4 END,
                 next_wait = CASE WHEN era IS NULL OR era = ?5 THEN next_wait END",
            params![account.0, log.to_bytes(), recovery.0, now, state.era.0],
        )?;
        transaction.execute("DELETE FROM device WHERE account = ?1", [account.0])?;
        for device in state.devices.values() {
            // The key belongs to who has signed that it does, and a device can only be in one account.
            transaction.execute(
                "INSERT OR IGNORE INTO device (key, account) VALUES (?1, ?2)",
                params![device.transport.0, account.0],
            )?;
            transaction.execute(
                "DELETE FROM former WHERE key = ?1 AND account = ?2",
                params![device.transport.0, account.0],
            )?;
        }
        for key in removed {
            transaction.execute(
                "INSERT OR IGNORE INTO former (key, account) VALUES (?1, ?2)",
                params![key.0, account.0],
            )?;
        }
        transaction.commit()
    }

    /// Since when the account is in its era, or 0 if that was before the server knew
    pub fn era_since(&self, account: &AccountId) -> Result<i64> {
        let sql = "SELECT era_since FROM account WHERE id = ?1";
        self.0.query_row(sql, [account.0], |r| r.get(0))
    }

    /// Whether this device was removed from the account
    pub fn was_removed(&self, key: &TransportId, account: &AccountId) -> Result<bool> {
        let sql = "SELECT EXISTS (SELECT 1 FROM former WHERE key = ?1 AND account = ?2)";
        self.0
            .query_row(sql, params![key.0, account.0], |r| r.get(0))
    }

    /// Everything about an account but its ID, so that a device that comes later can't bring it back
    pub fn delete(&mut self, account: &AccountId, now: i64) -> Result<()> {
        let transaction = self.0.transaction()?;
        for sql in [
            "DELETE FROM prekeys WHERE device IN (SELECT key FROM device WHERE account = ?1)",
            "DELETE FROM mail WHERE receiver IN (SELECT key FROM device WHERE account = ?1)",
            "DELETE FROM device WHERE account = ?1",
            "DELETE FROM former WHERE account = ?1",
            "DELETE FROM guest WHERE account = ?1",
            "DELETE FROM asking WHERE account = ?1",
            "DELETE FROM password WHERE account = ?1",
            "DELETE FROM code WHERE account = ?1",
            "DELETE FROM account WHERE id = ?1",
        ] {
            transaction.execute(sql, [account.0])?;
        }
        let sql = "INSERT OR REPLACE INTO gone (account, time) VALUES (?1, ?2)";
        transaction.execute(sql, params![account.0, now])?;
        transaction.commit()
    }

    pub fn is_gone(&self, account: &AccountId) -> Result<bool> {
        let sql = "SELECT EXISTS (SELECT 1 FROM gone WHERE account = ?1)";
        self.0.query_row(sql, [account.0], |r| r.get(0))
    }

    pub fn account_of(&self, device: &TransportId) -> Result<Option<AccountId>> {
        let sql = "SELECT account FROM device WHERE key = ?1";
        let id = self
            .0
            .query_row(sql, [device.0], |r| key(r, 0))
            .optional()?;
        Ok(id.map(AccountId))
    }

    pub fn devices_of(&self, account: &AccountId) -> Result<Vec<TransportId>> {
        let mut query = self
            .0
            .prepare("SELECT key FROM device WHERE account = ?1")?;
        let all = query.query_map([account.0], |r| Ok(TransportId(key(r, 0)?)))?;
        all.collect()
    }

    /// Whether nobody else has the name
    pub fn set_name(&self, account: &AccountId, name: &str) -> Result<bool> {
        let other = self.by_name(name)?;
        if other.is_some_and(|o| o != *account) {
            return Ok(false);
        }
        let sql = "UPDATE account SET name = ?2 WHERE id = ?1";
        self.0.execute(sql, params![account.0, name])?;
        Ok(true)
    }

    pub fn by_name(&self, name: &str) -> Result<Option<AccountId>> {
        let sql = "SELECT id FROM account WHERE name = ?1";
        let id = self.0.query_row(sql, [name], |r| key(r, 0)).optional()?;
        Ok(id.map(AccountId))
    }

    pub fn set_guests(&mut self, account: &AccountId, keys: &[TransportId]) -> Result<()> {
        let transaction = self.0.transaction()?;
        transaction.execute("DELETE FROM guest WHERE account = ?1", [account.0])?;
        for guest in keys.iter().take(GUESTS) {
            transaction.execute(
                "INSERT OR IGNORE INTO guest (key, account) VALUES (?1, ?2)",
                params![guest.0, account.0],
            )?;
        }
        transaction.commit()
    }

    pub fn is_guest_of(&self, key: &TransportId, account: &AccountId) -> Result<bool> {
        let sql = "SELECT EXISTS (SELECT 1 FROM guest WHERE key = ?1 AND account = ?2)";
        self.0
            .query_row(sql, params![key.0, account.0], |r| r.get(0))
    }

    /// Whether an account here has this device, or knows it
    pub fn is_known(&self, key: &TransportId) -> Result<bool> {
        let sql = "SELECT EXISTS (SELECT 1 FROM device WHERE key = ?1) OR EXISTS (SELECT 1 FROM guest WHERE key = ?1)";
        self.0.query_row(sql, [key.0], |r| r.get(0))
    }

    // -- Tickets -------------------------------------------------------------------------------------

    pub fn add_ticket(&self, word: &str, now: i64) -> Result<()> {
        let sql = "INSERT INTO ticket (word, time) VALUES (?1, ?2)";
        self.0.execute(sql, params![word, now]).map(drop)
    }

    pub fn use_ticket(&self, word: &str) -> Result<bool> {
        let gone = self
            .0
            .execute("DELETE FROM ticket WHERE word = ?1", [word])?;
        Ok(gone > 0)
    }

    // -- Mail ------------------------------------------------------------------------------------------

    /// Whether there was room for it
    pub fn send(
        &self,
        from: &TransportId,
        to: &TransportId,
        data: &[u8],
        now: i64,
    ) -> Result<bool> {
        let more = i64::try_from(data.len()).unwrap_or(i64::MAX);
        let used = |sql: &str, sender: Option<&TransportId>| {
            let read = |r: &Row| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?));
            match sender {
                Some(sender) => self.0.query_row(sql, params![to.0, sender.0], read),
                None => self.0.query_row(sql, params![to.0], read),
            }
        };
        let all = used(
            "SELECT count(*), coalesce(sum(length(data)), 0) FROM mail WHERE receiver = ?1",
            None,
        )?;
        let from_one = used(
            "SELECT count(*), coalesce(sum(length(data)), 0) FROM mail WHERE receiver = ?1 AND sender = ?2",
            Some(from),
        )?;
        let is_full = all.0 >= MESSAGES
            || all.1.saturating_add(more) > BYTES
            || from_one.0 >= FROM_ONE
            || from_one.1.saturating_add(more) > BYTES_FROM_ONE;
        if is_full {
            return Ok(false);
        }
        self.0.execute(
            "INSERT INTO mail (receiver, sender, data, time) VALUES (?1, ?2, ?3, ?4)",
            params![to.0, from.0, data, now],
        )?;
        Ok(true)
    }

    /// The oldest ones, up to so many bytes, but at least one if there is any
    pub fn fetch(&self, to: &TransportId, most: usize) -> Result<Vec<Message>> {
        let mut query = self.0.prepare(
            "SELECT number, sender, data FROM mail WHERE receiver = ?1 ORDER BY number LIMIT 100",
        )?;
        let mut rows = query.query([to.0])?;
        let mut messages: Vec<Message> = Vec::new();
        let mut size = 0;
        while let Some(row) = rows.next()? {
            let data: Vec<u8> = row.get(2)?;
            size += data.len();
            if size > most && !messages.is_empty() {
                break;
            }
            messages.push(Message {
                number: u64::try_from(row.get::<_, i64>(0)?).unwrap_or(0),
                from: TransportId(key(row, 1)?),
                data,
            });
        }
        Ok(messages)
    }

    pub fn drop_mail(&self, to: &TransportId, numbers: &[u64]) -> Result<()> {
        let mut query = self
            .0
            .prepare("DELETE FROM mail WHERE receiver = ?1 AND number = ?2")?;
        for number in numbers {
            let number = i64::try_from(*number).unwrap_or(-1);
            query.execute(params![to.0, number])?;
        }
        Ok(())
    }

    // -- One-time keys -----------------------------------------------------------------------------------

    pub fn set_prekeys(&self, of: &TransportId, set: &[u8]) -> Result<()> {
        let sql = "INSERT OR REPLACE INTO prekeys (device, data) VALUES (?1, ?2)";
        self.0.execute(sql, params![of.0, set]).map(drop)
    }

    pub fn prekeys(&self, of: &TransportId) -> Result<Option<Vec<u8>>> {
        let sql = "SELECT data FROM prekeys WHERE device = ?1";
        self.0.query_row(sql, [of.0], |r| r.get(0)).optional()
    }

    // -- Passwords ------------------------------------------------------------------------------------------

    pub fn set_password(&self, account: &AccountId, new: Option<&Password>) -> Result<()> {
        self.0
            .execute("DELETE FROM password WHERE account = ?1", [account.0])?;
        self.0
            .execute("DELETE FROM code WHERE account = ?1", [account.0])?;
        if let Some(new) = new {
            self.0.execute(
                "INSERT INTO password (account, email, how, hash, sealed) VALUES (?1, ?2, ?3, ?4, ?5)",
                params![account.0, new.email, new.how, new.hash, new.sealed],
            )?;
        }
        Ok(())
    }

    pub fn password(&self, account: &AccountId) -> Result<Option<Password>> {
        let sql = "SELECT email, how, hash, sealed, tries FROM password WHERE account = ?1";
        let read = |r: &Row| {
            Ok(Password {
                email: r.get(0)?,
                how: r.get(1)?,
                hash: key(r, 2)?,
                sealed: r.get(3)?,
                tries: r.get(4)?,
            })
        };
        self.0.query_row(sql, [account.0], read).optional()
    }

    /// Counted before looking, so that nobody gets more by asking many times at once
    pub fn set_tries(&self, account: &AccountId, tries: i64) -> Result<()> {
        let sql = "UPDATE password SET tries = ?2 WHERE account = ?1";
        self.0.execute(sql, params![account.0, tries]).map(drop)
    }

    /// What is said about accounts that don't exist or have no password. It has to be the same each time.
    pub fn nobody(&self, name: &str, how: &str, now: i64) -> Result<String> {
        let sql = "SELECT how FROM nobody WHERE name = ?1";
        if let Some(old) = self.0.query_row(sql, [name], |r| r.get(0)).optional()? {
            return Ok(old);
        }
        let sql = "INSERT INTO nobody (name, how, time) VALUES (?1, ?2, ?3)";
        self.0.execute(sql, params![name, how, now])?;
        self.0.execute(
            "DELETE FROM nobody WHERE name IN (SELECT name FROM nobody ORDER BY time DESC LIMIT -1 OFFSET ?1)",
            [NOBODIES],
        )?;
        Ok(how.to_owned())
    }

    pub fn set_code(&self, account: &AccountId, code: &Code) -> Result<()> {
        self.0.execute(
            "INSERT OR REPLACE INTO code (account, code, asker, message, until, tries) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![account.0, code.code, code.asker.0, code.message, code.until, code.tries],
        )?;
        Ok(())
    }

    pub fn code(&self, account: &AccountId) -> Result<Option<Code>> {
        let sql = "SELECT code, asker, message, until, tries FROM code WHERE account = ?1";
        let read = |r: &Row| {
            Ok(Code {
                code: r.get(0)?,
                asker: TransportId(key(r, 1)?),
                message: r.get(2)?,
                until: r.get(3)?,
                tries: r.get(4)?,
            })
        };
        self.0.query_row(sql, [account.0], read).optional()
    }

    pub fn drop_code(&self, account: &AccountId) -> Result<()> {
        self.0
            .execute("DELETE FROM code WHERE account = ?1", [account.0])
            .map(drop)
    }

    /// One of the devices of an account was here.
    pub fn seen(&self, account: &AccountId, now: i64) -> Result<()> {
        // Not each time, as that would wear out the disk.
        let sql = "UPDATE account SET seen = ?2 WHERE id = ?1 AND seen < ?2 - 3600";
        self.0.execute(sql, params![account.0, now]).map(drop)
    }

    pub fn last_seen(&self, account: &AccountId) -> Result<i64> {
        let sql = "SELECT seen FROM account WHERE id = ?1";
        self.0.query_row(sql, [account.0], |r| r.get(0))
    }

    // -- Getting back in ------------------------------------------------------------------------------------

    /// How long the devices of an account have to say no
    pub fn patience(&self, account: &AccountId, now: i64) -> Result<Patience> {
        let sql = "SELECT wait, next_wait, next_from FROM account WHERE id = ?1";
        let read = |r: &Row| {
            let next = r.get::<_, Option<u8>>(1)?.zip(r.get::<_, Option<i64>>(2)?);
            Ok(Patience {
                days: r.get(0)?,
                next: next.map(|(days, from)| Shorter {
                    days,
                    from: u64::try_from(from).unwrap_or(0),
                }),
            })
        };
        let kept = self.0.query_row(sql, [account.0], read).optional()?;
        let now = u64::try_from(now).unwrap_or(0);
        Ok(kept.unwrap_or_default().at(now))
    }

    pub fn set_patience(&self, account: &AccountId, new: &Patience) -> Result<()> {
        let next = new.next.map(|n| n.days);
        let from = new.next.map(|n| i64::try_from(n.from).unwrap_or(i64::MAX));
        let sql = "UPDATE account SET wait = ?2, next_wait = ?3, next_from = ?4 WHERE id = ?1";
        self.0
            .execute(sql, params![account.0, new.days, next, from])
            .map(drop)
    }

    pub fn set_piece(&self, account: &AccountId, sealed: Option<&[u8]>) -> Result<()> {
        let sql = "UPDATE account SET piece = ?2 WHERE id = ?1";
        self.0.execute(sql, params![account.0, sealed]).map(drop)
    }

    pub fn piece(&self, account: &AccountId) -> Result<Option<Vec<u8>>> {
        let sql = "SELECT piece FROM account WHERE id = ?1";
        let piece = self
            .0
            .query_row(sql, [account.0], |r| r.get(0))
            .optional()?;
        Ok(piece.flatten())
    }

    pub fn asking(&self, account: &AccountId) -> Result<Option<Asking>> {
        let sql =
            "SELECT asker, message, name, until, refused, signed_in FROM asking WHERE account = ?1";
        let read = |r: &Row| {
            Ok(Asking {
                asker: TransportId(key(r, 0)?),
                message: r.get(1)?,
                name: r.get(2)?,
                until: r.get(3)?,
                refused: r.get(4)?,
                is_signed_in: r.get(5)?,
            })
        };
        self.0.query_row(sql, [account.0], read).optional()
    }

    /// Someone wants the piece. There is one at a time, and after a no, nobody can ask for a while.
    pub fn ask(
        &self,
        account: &AccountId,
        asker: &TransportId,
        message: &[u8],
        name: &str,
        now: i64,
    ) -> Result<Asked> {
        if let Some(old) = self.asking(account)? {
            let is_same = old.asker == *asker && old.message == message;
            match old.refused {
                Some(refused) if now < refused.saturating_add(AFTER_NO) => return Ok(Asked::No),
                None if now < old.until && is_same => return Ok(Asked::Wait(old.until)),
                None if now < old.until => return Ok(Asked::No),
                None if now < old.until.saturating_add(OPEN) => {
                    return Ok(if is_same { Asked::Ready } else { Asked::No });
                }
                _ => {}
            }
        }
        // What has begun keeps this, whatever someone chooses later.
        let until = now + i64::from(self.patience(account, now)?.days) * DAY;
        self.begin(account, asker, message, name, until, false)?;
        Ok(match until > now {
            true => Asked::Wait(until),
            false => Asked::Ready,
        })
    }

    /// Someone had the password and the code. This also counts if somebody else has asked for the piece, as that only takes
    /// longer, but not after a no.
    pub fn sign_in(
        &self,
        account: &AccountId,
        code: &Code,
        name: &str,
        until: i64,
        now: i64,
    ) -> Result<bool> {
        let old = self.asking(account)?.and_then(|a| a.refused);
        if old.is_some_and(|r| now < r.saturating_add(AFTER_NO)) {
            return Ok(false);
        }
        self.begin(account, &code.asker, &code.message, name, until, true)?;
        Ok(true)
    }

    fn begin(
        &self,
        account: &AccountId,
        asker: &TransportId,
        message: &[u8],
        name: &str,
        until: i64,
        is_signed_in: bool,
    ) -> Result<()> {
        self.0.execute(
            "INSERT OR REPLACE INTO asking (account, asker, message, name, until, signed_in) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![account.0, asker.0, message, name, until, is_signed_in],
        )?;
        Ok(())
    }

    /// Nobody gets it. The one who has asked can't try again soon.
    pub fn refuse(&self, account: &AccountId, now: i64) -> Result<()> {
        let sql = "UPDATE asking SET refused = ?2 WHERE account = ?1 AND refused IS NULL";
        self.0.execute(sql, params![account.0, now]).map(drop)
    }

    // --------------------------------------------------------------------------------------------------------

    /// Forget what is too old.
    pub fn tidy(&self, now: i64) -> Result<()> {
        self.0
            .execute("DELETE FROM mail WHERE time < ?1", [now - KEPT])?;
        self.0.execute(
            "DELETE FROM asking WHERE coalesce(refused + ?1, until + ?2) < ?3",
            params![AFTER_NO, OPEN, now],
        )?;
        self.0.execute("DELETE FROM code WHERE until < ?1", [now])?;
        // Those of devices that are gone
        self.0.execute(
            "DELETE FROM prekeys WHERE device NOT IN (SELECT key FROM device)",
            [],
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(n: u8) -> TransportId {
        TransportId([n; 32])
    }

    #[test]
    fn mail_waits_and_goes() {
        let store = Store::in_memory().unwrap();
        for n in 0..5u8 {
            assert!(store.send(&id(1), &id(2), &[n; 100], 1000).unwrap());
        }
        let first = store.fetch(&id(2), 250).unwrap();
        assert_eq!(first.len(), 2);
        assert_eq!(store.fetch(&id(2), 1).unwrap().len(), 1);
        assert_eq!(first[0].from, id(1));
        // Nobody else can remove them.
        let numbers: Vec<_> = first.iter().map(|m| m.number).collect();
        store.drop_mail(&id(3), &numbers).unwrap();
        assert_eq!(store.fetch(&id(2), 1000).unwrap().len(), 5);
        store.drop_mail(&id(2), &numbers).unwrap();
        assert_eq!(store.fetch(&id(2), 1000).unwrap()[0].data, [2; 100]);
        store.tidy(1000 + KEPT + 1).unwrap();
        assert!(store.fetch(&id(2), 1000).unwrap().is_empty());
    }

    #[test]
    fn nobody_can_fill_a_mailbox() {
        let store = Store::in_memory().unwrap();
        let big = vec![0; 5 << 20];
        let sent = (0..10).filter(|_| store.send(&id(1), &id(2), &big, 0).unwrap());
        assert_eq!(sent.count(), 3);
        assert!(store.send(&id(3), &id(2), &big, 0).unwrap());
    }

    #[test]
    fn a_piece_takes_three_days() {
        let store = Store::in_memory().unwrap();
        let account = AccountId([7; 32]);
        let ask = |who: u8, now| store.ask(&account, &id(who), b"1", "New", now).unwrap();
        assert_eq!(ask(1, 0), Asked::Wait(3 * DAY));
        assert_eq!(ask(1, DAY), Asked::Wait(3 * DAY));
        // Someone else can't make it longer, or come in between.
        assert_eq!(ask(2, DAY), Asked::No);
        assert_eq!(ask(1, 3 * DAY), Asked::Ready);
        assert_eq!(ask(2, 3 * DAY), Asked::No);
        store.refuse(&account, 4 * DAY).unwrap();
        assert_eq!(ask(1, 4 * DAY), Asked::No);
        assert_eq!(ask(2, 10 * DAY), Asked::No);
        assert_eq!(ask(2, 19 * DAY), Asked::Wait(22 * DAY));
        // It is over some time after that.
        assert_eq!(ask(1, 40 * DAY), Asked::Wait(43 * DAY));
    }

    #[test]
    fn a_file_of_an_older_version() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(TABLES).unwrap();
        db.execute(
            "INSERT INTO account (id, log, recovery, changed) VALUES (?1, x'00', x'00', 5)",
            [[7u8; 32]],
        )
        .unwrap();
        let store = Store::set_up(db).unwrap();
        let account = AccountId([7; 32]);
        assert_eq!(store.patience(&account, 10).unwrap(), Patience::default());
        assert_eq!(store.era_since(&account).unwrap(), 0);
        let shorter = Patience::default().change(0, 10);
        store.set_patience(&account, &shorter).unwrap();
        assert_eq!(store.patience(&account, 10).unwrap(), shorter);

        // What begins before the shorter time counts keeps the longer one.
        let ask = |now| store.ask(&account, &id(1), b"1", "New", now).unwrap();
        assert_eq!(ask(DAY), Asked::Wait(4 * DAY));
        assert_eq!(store.patience(&account, 3 * DAY + 10).unwrap().days, 0);
        assert_eq!(ask(3 * DAY + 20), Asked::Wait(4 * DAY));
        assert_eq!(ask(4 * DAY), Asked::Ready);
        // After that, there is no waiting anymore.
        assert_eq!(ask(40 * DAY), Asked::Ready);
    }

    #[test]
    fn waiting_goes_on_after_a_restart() {
        let path =
            std::env::temp_dir().join(format!("byo-devices-server-{}.db", std::process::id()));
        let account = AccountId([7; 32]);
        let first = Store::open(&path).unwrap();
        let own = first.keys().unwrap().id();
        first.ask(&account, &id(1), b"1", "New", 0).unwrap();
        drop(first);
        let second = Store::open(&path).unwrap();
        assert_eq!(second.keys().unwrap().id(), own);
        assert_eq!(
            second.ask(&account, &id(1), b"1", "New", 3 * DAY).unwrap(),
            Asked::Ready
        );
        assert_eq!(second.check().unwrap(), "ok");
        drop(second);
        for end in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{end}", path.display()));
        }
    }

    #[test]
    fn tickets_are_for_one() {
        let store = Store::in_memory().unwrap();
        store.add_ticket("word", 0).unwrap();
        assert!(!store.use_ticket("other").unwrap());
        assert!(store.use_ticket("word").unwrap());
        assert!(!store.use_ticket("word").unwrap());
    }
}
