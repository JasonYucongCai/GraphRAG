use std::collections::{BTreeMap, HashSet};
use std::path::Path;

use anyhow::{Context, Result, bail, ensure};
use iws_si::{document::TEXT_SECTIONS, storage};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;

const GRAPH_SECTIONS: [&str; 4] = [
    "SI_Section_1_1",
    "SI_Section_1_3",
    "SI_Section_1_4",
    "SI_Section_1_5",
];

#[derive(Debug, Clone)]
pub struct GraphDocument {
    pub id_i: i64,
    pub si_id: String,
    pub source_path: String,
    pub title: String,
    pub abstract_text: String,
    pub outgoing_map: String,
    pub incoming_map: String,
    pub is_book_index: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct DocumentRecord {
    pub id_i: i64,
    pub si_id: String,
    pub source_path: String,
    pub is_book_index: bool,
    pub sections: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SearchHit {
    pub id_i: i64,
    pub si_id: String,
    pub title: String,
    pub excerpt: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct DatabaseInfo {
    pub database: String,
    pub protocol: String,
    pub document_count: i64,
    pub search_index_count: i64,
    pub default_anchor: Option<String>,
}

pub fn open_database(path: &Path, writable: bool) -> Result<Connection> {
    let path = path
        .canonicalize()
        .with_context(|| format!("SI database not found: {}", path.display()))?;
    let connection = storage::open(&path, writable)
        .with_context(|| format!("Open SI SQLite corpus: {}", path.display()))?;

    let protocol: String = connection.query_row(
        "SELECT value FROM metadata WHERE key = 'protocol'",
        [],
        |row| row.get(0),
    )?;
    ensure!(
        protocol == "SL_V3.0.9",
        "Unsupported SI format: {protocol}; this tool requires SL_V3.0.9"
    );
    validate_schema(&connection)?;
    Ok(connection)
}

pub fn validate_schema(connection: &Connection) -> Result<()> {
    let mut statement = connection.prepare("PRAGMA table_info(documents)")?;
    let columns = statement
        .query_map([], |row| row.get::<_, String>(1))?
        .collect::<rusqlite::Result<HashSet<_>>>()?;

    for column in [
        "id_i",
        "SI_ID",
        "source_path",
        "is_book_index",
        "SI_Section_5_2",
    ] {
        ensure!(
            columns.contains(column),
            "SI v3.0.9 documents table is missing column: {column}"
        );
    }
    for label in TEXT_SECTIONS {
        ensure!(
            columns.contains(label),
            "SI v3.0.9 documents table is missing entry: {label}"
        );
    }
    for label in GRAPH_SECTIONS {
        ensure!(
            TEXT_SECTIONS.contains(&label),
            "The iws-si section map does not define required graph entry: {label}"
        );
    }
    let has_fts: bool = connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master
         WHERE type = 'table' AND name = 'documents_fts')",
        [],
        |row| row.get(0),
    )?;
    ensure!(has_fts, "SI v3.0.9 search table documents_fts is missing");
    Ok(())
}

pub fn database_info(connection: &Connection, path: &Path) -> Result<DatabaseInfo> {
    let protocol: String = connection.query_row(
        "SELECT value FROM metadata WHERE key = 'protocol'",
        [],
        |row| row.get(0),
    )?;
    let document_count =
        connection.query_row("SELECT count(*) FROM documents", [], |row| row.get(0))?;
    let search_index_count =
        connection.query_row("SELECT count(*) FROM documents_fts", [], |row| row.get(0))?;
    let default_anchor = connection
        .query_row(
            "SELECT SI_ID FROM documents ORDER BY is_book_index ASC, id_i LIMIT 1",
            [],
            |row| row.get(0),
        )
        .optional()?;

    Ok(DatabaseInfo {
        database: path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("corpus.sqlite")
            .to_owned(),
        protocol,
        document_count,
        search_index_count,
        default_anchor,
    })
}

pub fn resolve_document_id(connection: &Connection, selector: &str) -> Result<String> {
    let selector = selector.trim();
    ensure!(!selector.is_empty(), "Document selector must not be empty");

    let exact = connection
        .query_row(
            "SELECT SI_ID FROM documents WHERE SI_ID = ?1",
            [selector],
            |row| row.get::<_, String>(0),
        )
        .optional()?;
    if let Some(si_id) = exact {
        return Ok(si_id);
    }

    if selector.len() >= 8 {
        let matches = connection
            .prepare(
                "SELECT SI_ID FROM documents
                 WHERE substr(SI_ID, 1, length(?1)) = ?1
                 ORDER BY SI_ID LIMIT 2",
            )?
            .query_map([selector], |row| row.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        match matches.as_slice() {
            [si_id] => return Ok(si_id.clone()),
            [] => {}
            _ => bail!("Ambiguous SI_ID prefix; use a longer prefix or full SI_ID"),
        }
    }

    let matches = connection
        .prepare(
            "SELECT SI_ID FROM documents
             WHERE SI_Section_1_1 = ?1 COLLATE NOCASE
             ORDER BY SI_ID LIMIT 2",
        )?
        .query_map([selector], |row| row.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    match matches.as_slice() {
        [si_id] => Ok(si_id.clone()),
        [] => bail!("SI document not found: {selector}"),
        _ => bail!("Ambiguous document title; use its full SI_ID"),
    }
}

pub fn read_document(connection: &Connection, selector: &str) -> Result<DocumentRecord> {
    let si_id = resolve_document_id(connection, selector)?;
    let section_columns = TEXT_SECTIONS.join(", ");
    let sql = format!(
        "SELECT id_i, SI_ID, source_path, is_book_index, {section_columns}
         FROM documents WHERE SI_ID = ?1"
    );

    connection
        .query_row(&sql, [si_id], |row| {
            let mut sections = BTreeMap::new();
            for (position, label) in TEXT_SECTIONS.iter().enumerate() {
                sections.insert((*label).to_owned(), row.get(position + 4)?);
            }
            Ok(DocumentRecord {
                id_i: row.get(0)?,
                si_id: row.get(1)?,
                source_path: row.get(2)?,
                is_book_index: row.get(3)?,
                sections,
            })
        })
        .context("Read SI document")
}

pub fn load_graph_documents(connection: &Connection) -> Result<Vec<GraphDocument>> {
    let section_columns = GRAPH_SECTIONS.join(", ");
    let sql = format!(
        "SELECT id_i, SI_ID, source_path, is_book_index, {section_columns}
         FROM documents ORDER BY id_i"
    );
    let mut statement = connection.prepare(&sql)?;
    let documents = statement
        .query_map([], |row| {
            Ok(GraphDocument {
                id_i: row.get(0)?,
                si_id: row.get(1)?,
                source_path: row.get(2)?,
                is_book_index: row.get(3)?,
                title: row.get(4)?,
                abstract_text: row.get(5)?,
                outgoing_map: row.get(6)?,
                incoming_map: row.get(7)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(documents)
}

pub fn list_documents(connection: &Connection, limit: u32, offset: u32) -> Result<Vec<SearchHit>> {
    validate_page(limit, offset)?;
    let mut statement = connection.prepare(
        "SELECT id_i, SI_ID, SI_Section_1_1, SI_Section_1_3
         FROM documents
         ORDER BY is_book_index DESC, SI_ID
         LIMIT ?1 OFFSET ?2",
    )?;
    let hits = statement
        .query_map(params![limit, offset], |row| {
            Ok(SearchHit {
                id_i: row.get(0)?,
                si_id: row.get(1)?,
                title: row.get(2)?,
                excerpt: row.get(3)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(hits)
}

pub fn search_documents(
    connection: &Connection,
    query: &str,
    limit: u32,
) -> Result<Vec<SearchHit>> {
    ensure!(!query.trim().is_empty(), "Search query must not be empty");
    ensure!(
        (1..=1000).contains(&limit),
        "Limit must be between 1 and 1000"
    );

    let mut statement = connection.prepare(
        "SELECT documents.id_i, documents_fts.SI_ID, documents_fts.title,
                snippet(documents_fts, 2, '[', ']', ' ... ', 24)
         FROM documents_fts
         JOIN documents USING (SI_ID)
         WHERE documents_fts MATCH ?1
         ORDER BY rank
         LIMIT ?2",
    )?;
    let hits = statement
        .query_map(params![query, limit], |row| {
            Ok(SearchHit {
                id_i: row.get(0)?,
                si_id: row.get(1)?,
                title: row.get(2)?,
                excerpt: row.get(3)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(hits)
}

fn validate_page(limit: u32, _offset: u32) -> Result<()> {
    ensure!(
        (1..=1000).contains(&limit),
        "Limit must be between 1 and 1000"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn database_info_prefers_content_documents_for_the_default_anchor() -> Result<()> {
        let connection = Connection::open_in_memory()?;
        connection.execute_batch(
            "CREATE TABLE metadata (key TEXT PRIMARY KEY, value TEXT NOT NULL);
             INSERT INTO metadata VALUES ('protocol', 'SL_V3.0.9');
             CREATE TABLE documents (id_i INTEGER PRIMARY KEY, SI_ID TEXT NOT NULL, is_book_index INTEGER NOT NULL);
             INSERT INTO documents VALUES (1, 'book-index', 1), (2, 'content-entry', 0);
             CREATE VIRTUAL TABLE documents_fts USING fts5(content);
             INSERT INTO documents_fts (content) VALUES ('book'), ('entry');",
        )?;

        let info = database_info(&connection, Path::new("corpus.sqlite"))?;

        assert_eq!(info.default_anchor.as_deref(), Some("content-entry"));
        Ok(())
    }
}
