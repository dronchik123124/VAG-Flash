use std::path::Path;

use rusqlite::{Connection, params};

use super::error::PoiError;
use super::model::{Language, PoiSet};
use super::morton;

// DDL as it appears in a package that works on MIB2 High units; sqlite_master keeps this text.
pub const HIGH_SCHEMA: [&str; 3] = [
    "CREATE VIRTUAL TABLE poicoord USING rtree (poiid INTEGER,latmin REAL,latmax REAL,lonmin REAL,lonmax REAL)",
    "CREATE VIRTUAL TABLE poiname USING fts3 (name TEXT)",
    "CREATE TABLE poidata (poiid INTEGER, type INTEGER, namephon TEXT, ccode INTEGER, zipcode TEXT, city TEXT, street TEXT, housenr TEXT, phone TEXT, ntlimportance INTEGER, exttype TEXT, extcont TEXT, warning TEXT, warnphon TEXT, CONSTRAINT PK_poidata PRIMARY KEY (poiid))",
];

/// Writes `poidata.db`. A point's id is its position over all categories, from 1;
/// its type is the index of its category.
pub fn write_high(path: &Path, set: &PoiSet) -> Result<(), PoiError> {
    let mut conn = Connection::open(path)?;
    // The unit reads 1 KiB pages and a rollback journal; both must be set before the first table.
    conn.pragma_update(None, "page_size", 1024)?;
    conn.pragma_update(None, "journal_mode", "DELETE")?;
    for ddl in HIGH_SCHEMA {
        conn.execute_batch(ddl)?;
    }
    let tx = conn.transaction()?;
    {
        let mut coord = tx.prepare("INSERT INTO poicoord (poiid, latmin, latmax, lonmin, lonmax) VALUES (?1, ?2, ?2, ?3, ?3)")?;
        let mut name = tx.prepare("INSERT INTO poiname (docid, name) VALUES (?1, ?2)")?;
        let mut data = tx.prepare(
            "INSERT INTO poidata (poiid, type, ccode, zipcode, city, street, housenr, phone) VALUES (?1, ?2, 0, ?3, ?4, ?5, ?6, ?7)",
        )?;
        let mut id = 0i64;
        for (ty, category) in (0i64..).zip(&set.categories) {
            for p in &category.points {
                id += 1;
                coord.execute(params![id, p.lat, p.lon])?;
                name.execute(params![id, p.name])?;
                data.execute(params![
                    id,
                    ty,
                    p.zip,
                    p.city,
                    p.street,
                    p.house_number,
                    p.phone
                ])?;
            }
        }
    }
    tx.commit()?;
    conn.execute("INSERT INTO poiname(poiname) VALUES('optimize')", [])?;
    conn.close().map_err(|(_, e)| e)?;
    Ok(())
}

// DDL of a database that works on MST2 units, in the order the reference file has it.
pub const TSD_SCHEMA: [&str; 6] = [
    "CREATE TABLE infoDB( nameDB TEXT NOT NULL,dataModel TEXT,version TEXT,comment TEXT,DBTSConform INTEGER NOT NULL,isDirty INTEGER )",
    "CREATE TABLE pPoiAddressTable( pPoiId INTEGER unique primary key,catId INTEGER NOT NULL,mortonCode INTEGER NOT NULL,name TEXT NOT NULL,stateAbbreviation TEXT ,country TEXT ,province TEXT ,city TEXT ,street TEXT,streetnumber TEXT ,junction TEXT ,zipCode TEXT ,telephone TEXT ,contacts BLOB ,extContent BLOB ,version TEXT,isDirty INTEGER , foreign key(catId) REFERENCES pPoiCategoryTable(catId) ON UPDATE CASCADE)",
    "CREATE TABLE pPoiCategoryTable( catId INTEGER UNIQUE PRIMARY KEY,categoryDefaultName TEXT NOT NULL UNIQUE,warning INTEGER NOT NULL,warnMessage TEXT ,catScaleLevel INTEGER ,activationRadius INTEGER,phoneticString TEXT ,isLocalCategory INTEGER,version TEXT ,isDirty INTEGER )",
    "CREATE TABLE pPoiIconTable( iconId INTEGER primary key,catId INTEGER NOT NULL,iconSet INTEGER NOT NULL,scaleLevel INTEGER ,collectionId INTEGER ,usageTypeMask INTEGER ,iconDisplayArrangement INTEGER,iconDrawingPriority INTEGER ,version TEXT ,iconName TEXT NOT NULL,iconImage BLOB , foreign key(catId) REFERENCES pPoiCategoryTable(catId))",
    "CREATE TABLE pPoiSystemTable( pPoiId INTEGER UNIQUE PRIMARY KEY,catId INTEGER NOT NULL,priority INTEGER,sortIndex INTEGER ,personalComment TEXT ,str1 TEXT ,str2 TEXT ,int1 INTEGER ,int2 INTEGER ,version TEXT,isDirty INTEGER , FOREIGN KEY(catId) REFERENCES pPoiCategoryTable(catId) ON UPDATE CASCADE)",
    "CREATE VIRTUAL TABLE pPoiFtsTable USING fts4 ( pPoiId INTEGER NOT NULL,name TEXT NOT NULL)",
];

/// Category ids start here; the category at index `i` gets `TSD_CATEGORY_BASE + i`.
pub const TSD_CATEGORY_BASE: i64 = 2001;
/// `iconSet` values the reference file has for every category: one row each, same file.
const TSD_ICON_SETS: [i64; 2] = [1, 2];

/// Writes `poidata.db3`. Point ids are as in the High database; icons are files next to
/// the database (`icon/<key>.png`), not blobs.
pub fn write_tsd(path: &Path, set: &PoiSet, language: &Language) -> Result<(), PoiError> {
    let mut conn = Connection::open(path)?;
    conn.pragma_update(None, "page_size", 4096)?;
    conn.pragma_update(None, "journal_mode", "DELETE")?;
    for ddl in TSD_SCHEMA {
        conn.execute_batch(ddl)?;
    }
    let tx = conn.transaction()?;
    {
        tx.execute(
            "INSERT INTO infoDB (nameDB, dataModel, version, comment, DBTSConform, isDirty) VALUES ('Personal POI', '1.1.1', '1.0', 'Personal POI', 0, 0)",
            [],
        )?;
        let mut category = tx.prepare("INSERT INTO pPoiCategoryTable (catId, categoryDefaultName, warning) VALUES (?1, ?2, ?3)")?;
        let mut icon = tx.prepare(
            "INSERT INTO pPoiIconTable (iconId, catId, iconSet, iconName) VALUES (?1, ?2, ?3, ?4)",
        )?;
        let mut icon_id = 0i64;
        for (index, c) in (0i64..).zip(&set.categories) {
            let cat_id = TSD_CATEGORY_BASE + index;
            let name = c.names.get(language).map_or("", String::as_str);
            category.execute(params![cat_id, name, i64::from(c.warnable)])?;
            for icon_set in TSD_ICON_SETS {
                icon_id += 1;
                icon.execute(params![icon_id, cat_id, icon_set, format!("{}.png", c.key)])?;
            }
        }
        let mut address = tx.prepare(
            "INSERT INTO pPoiAddressTable (pPoiId, catId, mortonCode, name, country, city, street, streetnumber, zipCode, telephone) VALUES (?1, ?2, ?3, ?4, 'UA', ?5, ?6, ?7, ?8, ?9)",
        )?;
        let mut system =
            tx.prepare("INSERT INTO pPoiSystemTable (pPoiId, catId) VALUES (?1, ?2)")?;
        let mut fts =
            tx.prepare("INSERT INTO pPoiFtsTable (docid, pPoiId, name) VALUES (?1, ?1, ?2)")?;
        let mut id = 0i64;
        for (index, c) in (0i64..).zip(&set.categories) {
            let cat_id = TSD_CATEGORY_BASE + index;
            for p in &c.points {
                id += 1;
                address.execute(params![
                    id,
                    cat_id,
                    morton::code(p.lat, p.lon),
                    p.name,
                    p.city,
                    p.street,
                    p.house_number,
                    p.zip,
                    p.phone
                ])?;
                system.execute(params![id, cat_id])?;
                fts.execute(params![id, p.name])?;
            }
        }
    }
    tx.commit()?;
    conn.execute(
        "INSERT INTO pPoiFtsTable(pPoiFtsTable) VALUES('optimize')",
        [],
    )?;
    conn.close().map_err(|(_, e)| e)?;
    Ok(())
}
