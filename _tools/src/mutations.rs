use anyhow::{Context, Result, ensure};
use clap::ValueEnum;
use percent_encoding::percent_decode_str;
use rusqlite::{Connection, Transaction, TransactionBehavior, params};
use serde::Serialize;

use crate::database;
use crate::graph::{MapKindFilter, TraversalDirection, map_kind_for_direction};

#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize, ValueEnum)]
#[serde(rename_all = "snake_case")]
#[clap(rename_all = "snake_case")]
pub enum LinkKind {
    Source,
    Content,
}

impl From<LinkKind> for MapKindFilter {
    fn from(value: LinkKind) -> Self {
        match value {
            LinkKind::Source => Self::Source,
            LinkKind::Content => Self::Content,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct LinkMutation {
    pub status: String,
    pub source_si_id: String,
    pub target_si_id: String,
    pub kind: LinkKind,
    pub updated_sections: Vec<String>,
}

struct MapFields {
    title: String,
    outgoing: String,
    incoming: String,
}

pub fn link_documents(
    connection: &mut Connection,
    source_selector: &str,
    target_selector: &str,
    kind: LinkKind,
) -> Result<LinkMutation> {
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let source_si_id = database::resolve_document_id(&transaction, source_selector)?;
    let target_si_id = database::resolve_document_id(&transaction, target_selector)?;
    ensure!(
        source_si_id != target_si_id,
        "A document cannot link to itself"
    );
    let source = load_map_fields(&transaction, &source_si_id)?;
    let target = load_map_fields(&transaction, &target_si_id)?;
    let map_kind = MapKindFilter::from(kind);

    let outgoing_exists = declaration_exists(
        &source.outgoing,
        TraversalDirection::Outgoing,
        map_kind,
        &target_si_id,
    );
    let incoming_exists = declaration_exists(
        &target.incoming,
        TraversalDirection::Incoming,
        map_kind,
        &source_si_id,
    );

    let next_outgoing = if outgoing_exists {
        source.outgoing.clone()
    } else {
        append_map_link(
            &source.outgoing,
            TraversalDirection::Outgoing,
            map_kind,
            &target.title,
            &target_si_id,
        )
    };
    let next_incoming = if incoming_exists {
        target.incoming.clone()
    } else {
        append_map_link(
            &target.incoming,
            TraversalDirection::Incoming,
            map_kind,
            &source.title,
            &source_si_id,
        )
    };

    let mut updated_sections = Vec::new();
    if save_map_section(
        &transaction,
        &source_si_id,
        "SI_Section_1_4",
        &source.outgoing,
        &next_outgoing,
    )? {
        updated_sections.push(format!("{source_si_id}:SI_Section_1_4"));
    }
    if save_map_section(
        &transaction,
        &target_si_id,
        "SI_Section_1_5",
        &target.incoming,
        &next_incoming,
    )? {
        updated_sections.push(format!("{target_si_id}:SI_Section_1_5"));
    }
    transaction.commit()?;

    Ok(LinkMutation {
        status: if updated_sections.is_empty() {
            "unchanged".to_owned()
        } else {
            "updated".to_owned()
        },
        source_si_id,
        target_si_id,
        kind,
        updated_sections,
    })
}

pub fn unlink_documents(
    connection: &mut Connection,
    source_selector: &str,
    target_selector: &str,
    kind: LinkKind,
) -> Result<LinkMutation> {
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let source_si_id = database::resolve_document_id(&transaction, source_selector)?;
    let target_si_id = database::resolve_document_id(&transaction, target_selector)?;
    ensure!(
        source_si_id != target_si_id,
        "A document cannot link to itself"
    );
    let source = load_map_fields(&transaction, &source_si_id)?;
    let target = load_map_fields(&transaction, &target_si_id)?;
    let map_kind = MapKindFilter::from(kind);

    let (next_outgoing, outgoing_removed) = remove_map_link(
        &source.outgoing,
        TraversalDirection::Outgoing,
        map_kind,
        &target_si_id,
    )?;
    let (next_incoming, incoming_removed) = remove_map_link(
        &target.incoming,
        TraversalDirection::Incoming,
        map_kind,
        &source_si_id,
    )?;

    let mut updated_sections = Vec::new();
    if outgoing_removed
        && save_map_section(
            &transaction,
            &source_si_id,
            "SI_Section_1_4",
            &source.outgoing,
            &next_outgoing,
        )?
    {
        updated_sections.push(format!("{source_si_id}:SI_Section_1_4"));
    }
    if incoming_removed
        && save_map_section(
            &transaction,
            &target_si_id,
            "SI_Section_1_5",
            &target.incoming,
            &next_incoming,
        )?
    {
        updated_sections.push(format!("{target_si_id}:SI_Section_1_5"));
    }
    transaction.commit()?;

    Ok(LinkMutation {
        status: if updated_sections.is_empty() {
            "unchanged".to_owned()
        } else {
            "updated".to_owned()
        },
        source_si_id,
        target_si_id,
        kind,
        updated_sections,
    })
}

fn load_map_fields(connection: &Connection, si_id: &str) -> Result<MapFields> {
    connection
        .query_row(
            "SELECT SI_Section_1_1, SI_Section_1_4, SI_Section_1_5
             FROM documents WHERE SI_ID = ?1",
            [si_id],
            |row| {
                Ok(MapFields {
                    title: row.get(0)?,
                    outgoing: row.get(1)?,
                    incoming: row.get(2)?,
                })
            },
        )
        .with_context(|| format!("Read local maps for SI_ID {si_id}"))
}

fn declaration_exists(
    field: &str,
    direction: TraversalDirection,
    kind: MapKindFilter,
    target_si_id: &str,
) -> bool {
    map_kind_for_direction(field, direction)
        .iter()
        .any(|reference| {
            reference.kind == kind && reference_si_id(&reference.destination) == target_si_id
        })
}

fn append_map_link(
    field: &str,
    direction: TraversalDirection,
    kind: MapKindFilter,
    label: &str,
    target_si_id: &str,
) -> String {
    let (heading, number) = match (direction, kind) {
        (TraversalDirection::Outgoing, MapKindFilter::Source) => ("### 1.4.1. Source Map", "1.4.1"),
        (TraversalDirection::Outgoing, MapKindFilter::Content) => {
            ("### 1.4.2. Content Map", "1.4.2")
        }
        (TraversalDirection::Incoming, MapKindFilter::Source) => ("### 1.5.1. Source Map", "1.5.1"),
        (TraversalDirection::Incoming, MapKindFilter::Content) => {
            ("### 1.5.2. Content Map", "1.5.2")
        }
        _ => unreachable!("link mutations use only source or content maps"),
    };
    let safe_label = escape_label(label);
    let line = format!("- [{safe_label}]({target_si_id}.md)");

    if let Some((body_start, body_end)) = subsection_range(field, number) {
        let body = &field[body_start..body_end];
        let mut next_body = if body.trim().eq_ignore_ascii_case("none recorded.") {
            String::new()
        } else {
            body.to_owned()
        };
        if !next_body.is_empty() && !next_body.ends_with('\n') {
            next_body.push('\n');
        }
        if next_body.trim().is_empty() {
            next_body.push('\n');
        }
        next_body.push_str(&line);
        next_body.push('\n');
        let mut result = String::with_capacity(field.len() + line.len() + heading.len() + 8);
        result.push_str(&field[..body_start]);
        result.push_str(&next_body);
        result.push_str(&field[body_end..]);
        return result;
    }

    let mut prefix = field.trim_end().to_owned();
    if prefix.eq_ignore_ascii_case("none recorded.") {
        prefix.clear();
    }
    if !prefix.is_empty() {
        prefix.push_str("\n\n");
    }
    prefix.push_str(heading);
    prefix.push_str("\n\n");
    prefix.push_str(&line);
    prefix.push('\n');
    prefix
}

fn remove_map_link(
    field: &str,
    direction: TraversalDirection,
    kind: MapKindFilter,
    target_si_id: &str,
) -> Result<(String, bool)> {
    let references = map_kind_for_direction(field, direction);
    let mut line_indexes = Vec::new();
    for reference in references.iter().filter(|reference| {
        reference.kind == kind && reference_si_id(&reference.destination) == target_si_id
    }) {
        let line_index = reference
            .line
            .checked_sub(1)
            .context("Invalid local-map line number")?;
        let line = field
            .split_inclusive('\n')
            .nth(line_index)
            .with_context(|| format!("Local-map line {} no longer exists", reference.line))?;
        ensure!(
            is_single_link_line(line, &reference.destination),
            "Refusing to remove a non-canonical or multi-link map line; edit the SI entry explicitly"
        );
        line_indexes.push(line_index);
    }
    if line_indexes.is_empty() {
        return Ok((field.to_owned(), false));
    }

    line_indexes.sort_unstable();
    line_indexes.dedup();
    let next = field
        .split_inclusive('\n')
        .enumerate()
        .filter_map(|(index, line)| (!line_indexes.contains(&index)).then_some(line))
        .collect::<String>();
    Ok((next, true))
}

fn is_single_link_line(line: &str, destination: &str) -> bool {
    let mut content = line.trim();
    if let Some(rest) = content
        .strip_prefix("- ")
        .or_else(|| content.strip_prefix("* "))
        .or_else(|| content.strip_prefix("+ "))
    {
        content = rest.trim();
    }
    if !content.contains("](") {
        return false;
    }
    if !content.starts_with('[') || content.matches("](").count() != 1 {
        return false;
    }
    let plain = format!("]({destination})");
    let angle = format!("](<{destination}>)");
    content.ends_with(&plain) || content.ends_with(&angle)
}

fn reference_si_id(destination: &str) -> String {
    let path = destination.split('#').next().unwrap_or(destination);
    let decoded = percent_decode_str(path)
        .decode_utf8()
        .map(|value| value.into_owned())
        .unwrap_or_else(|_| path.to_owned());
    let filename = decoded.rsplit(['/', '\\']).next().unwrap_or(&decoded);
    filename
        .strip_suffix(".md")
        .or_else(|| filename.strip_suffix(".MD"))
        .unwrap_or(filename)
        .to_owned()
}

fn subsection_range(field: &str, wanted_number: &str) -> Option<(usize, usize)> {
    let mut offset = 0usize;
    let mut matched_body_start = None;
    for line in field.split_inclusive('\n') {
        let line_without_newline = line.trim_end_matches(['\r', '\n']);
        if heading_level(line_without_newline).is_some_and(|level| level <= 3) {
            if matched_body_start.is_some() {
                return Some((matched_body_start?, offset));
            }
            if local_heading_number(line_without_newline).as_deref() == Some(wanted_number) {
                matched_body_start = Some(offset + line.len());
            }
        }
        offset += line.len();
    }
    matched_body_start.map(|body_start| (body_start, field.len()))
}

fn heading_level(line: &str) -> Option<usize> {
    let trimmed = line.trim_start();
    let count = trimmed
        .chars()
        .take_while(|character| *character == '#')
        .count();
    (count > 0 && count <= 6 && trimmed[count..].starts_with(' ')).then_some(count)
}

fn local_heading_number(line: &str) -> Option<String> {
    let level = heading_level(line)?;
    if level != 3 {
        return None;
    }
    let text = line.trim_start().trim_start_matches('#').trim();
    let token = text.split_whitespace().next()?;
    Some(token.trim_end_matches('.').to_owned())
}

fn escape_label(label: &str) -> String {
    label
        .replace('\\', "\\\\")
        .replace('[', "\\[")
        .replace(']', "\\]")
        .replace(['\r', '\n'], " ")
        .trim()
        .to_owned()
}

fn save_map_section(
    transaction: &Transaction<'_>,
    si_id: &str,
    section: &str,
    previous: &str,
    next: &str,
) -> Result<bool> {
    if previous == next {
        return Ok(false);
    }
    ensure!(
        matches!(section, "SI_Section_1_4" | "SI_Section_1_5"),
        "Only local-map sections may be edited by this tool"
    );
    transaction.execute(
        "INSERT INTO section_history (SI_ID, section, previous_value)
         VALUES (?1, ?2, ?3)",
        params![si_id, section, previous],
    )?;
    let sql = format!(
        "UPDATE documents SET {section} = ?1,
         updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
         WHERE SI_ID = ?2"
    );
    let updated = transaction.execute(&sql, params![next, si_id])?;
    ensure!(
        updated == 1,
        "SI document disappeared during local-map update"
    );
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::params;

    const A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa-ISBN123-a";
    const B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb-ISBN123-b";

    fn database() -> Result<Connection> {
        let connection = Connection::open_in_memory()?;
        connection.execute_batch(iws_si::storage::SCHEMA)?;
        Ok(connection)
    }

    fn insert_document(connection: &Connection, si_id: &str, title: &str) -> Result<()> {
        connection.execute(
            "INSERT INTO documents
                (SI_ID, SI_Section_1_1, source_path, source_sha256, original_markdown)
             VALUES (?1, ?2, ?3, '', '')",
            params![si_id, title, format!("{si_id}.md")],
        )?;
        Ok(())
    }

    #[test]
    fn link_updates_both_map_entries_and_appends_history_atomically() -> Result<()> {
        let mut connection = database()?;
        insert_document(&connection, A, "Alpha")?;
        insert_document(&connection, B, "Beta")?;

        let change = link_documents(&mut connection, A, B, LinkKind::Source)?;
        assert_eq!(change.status, "updated");
        assert_eq!(change.updated_sections.len(), 2);

        let source = database::read_document(&connection, A)?;
        let target = database::read_document(&connection, B)?;
        assert!(source.sections["SI_Section_1_4"].contains(&format!("[Beta]({B}.md)")));
        assert!(target.sections["SI_Section_1_5"].contains(&format!("[Alpha]({A}.md)")));
        let history: i64 =
            connection.query_row("SELECT count(*) FROM section_history", [], |row| row.get(0))?;
        assert_eq!(history, 2);

        let graph = crate::graph::KnowledgeGraph::from_connection(&connection)?;
        let view = graph.local_view(A, 1, TraversalDirection::Both, MapKindFilter::All)?;
        assert_eq!(view.edges.len(), 1);
        assert_eq!(view.edges[0].declarations.len(), 2);
        Ok(())
    }

    #[test]
    fn link_is_idempotent() -> Result<()> {
        let mut connection = database()?;
        insert_document(&connection, A, "Alpha")?;
        insert_document(&connection, B, "Beta")?;

        link_documents(&mut connection, A, B, LinkKind::Content)?;
        let second = link_documents(&mut connection, A, B, LinkKind::Content)?;
        assert_eq!(second.status, "unchanged");
        let history: i64 =
            connection.query_row("SELECT count(*) FROM section_history", [], |row| row.get(0))?;
        assert_eq!(history, 2);
        Ok(())
    }

    #[test]
    fn unlink_removes_only_the_selected_typed_map_entries() -> Result<()> {
        let mut connection = database()?;
        insert_document(&connection, A, "Alpha")?;
        insert_document(&connection, B, "Beta")?;
        link_documents(&mut connection, A, B, LinkKind::Source)?;
        link_documents(&mut connection, A, B, LinkKind::Content)?;

        let result = unlink_documents(&mut connection, A, B, LinkKind::Source)?;
        assert_eq!(result.status, "updated");
        let source = database::read_document(&connection, A)?;
        let target = database::read_document(&connection, B)?;
        let outgoing = map_kind_for_direction(
            &source.sections["SI_Section_1_4"],
            TraversalDirection::Outgoing,
        );
        let incoming = map_kind_for_direction(
            &target.sections["SI_Section_1_5"],
            TraversalDirection::Incoming,
        );
        assert!(!outgoing.iter().any(|reference| {
            reference.kind == MapKindFilter::Source && reference_si_id(&reference.destination) == B
        }));
        assert!(outgoing.iter().any(|reference| {
            reference.kind == MapKindFilter::Content && reference_si_id(&reference.destination) == B
        }));
        assert!(!incoming.iter().any(|reference| {
            reference.kind == MapKindFilter::Source && reference_si_id(&reference.destination) == A
        }));
        assert!(incoming.iter().any(|reference| {
            reference.kind == MapKindFilter::Content && reference_si_id(&reference.destination) == A
        }));
        Ok(())
    }

    #[test]
    fn unlink_refuses_to_delete_multiple_links_on_one_line() -> Result<()> {
        let mut connection = database()?;
        insert_document(&connection, A, "Alpha")?;
        insert_document(&connection, B, "Beta")?;
        connection.execute(
            "UPDATE documents SET SI_Section_1_4 = ?1 WHERE SI_ID = ?2",
            params![
                format!("### 1.4.2. Content Map\n- [Beta]({B}.md) and [other]({B}.md)"),
                A
            ],
        )?;
        connection.execute(
            "UPDATE documents SET SI_Section_1_5 = ?1 WHERE SI_ID = ?2",
            params![format!("### 1.5.2. Content Map\n- [Alpha]({A}.md)"), B],
        )?;

        let error = unlink_documents(&mut connection, A, B, LinkKind::Content)
            .expect_err("multi-link lines are not safe to remove");
        assert!(error.to_string().contains("Refusing to remove"));
        Ok(())
    }
}
