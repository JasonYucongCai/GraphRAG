use std::net::SocketAddr;
use std::path::PathBuf;

use anyhow::{Result, ensure};
use clap::{Parser, Subcommand};
use iws_knowledge_graph::{
    database,
    graph::{KnowledgeGraph, MapKindFilter, TraversalDirection},
    mutations::{LinkKind, link_documents, unlink_documents},
    server,
};
use serde::Serialize;

#[derive(Debug, Parser)]
#[command(
    name = "iws-knowledge-graph",
    version,
    about = "Build local graphs directly from SL v3.0.9 SI SQLite corpora"
)]
struct Arguments {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    Info {
        #[arg(long)]
        database: PathBuf,
    },
    List {
        #[arg(long)]
        database: PathBuf,
        #[arg(long, default_value_t = 20)]
        limit: u32,
        #[arg(long, default_value_t = 0)]
        offset: u32,
    },
    Search {
        #[arg(long)]
        database: PathBuf,
        query: String,
        #[arg(long, default_value_t = 20)]
        limit: u32,
    },
    Read {
        #[arg(long)]
        database: PathBuf,
        #[arg(long)]
        id: String,
    },
    Graph {
        #[arg(long)]
        database: PathBuf,
        #[arg(long)]
        anchor: String,
        #[arg(long, default_value_t = 3)]
        depth: u8,
        #[arg(long, value_enum, default_value_t = TraversalDirection::Both)]
        direction: TraversalDirection,
        #[arg(long, value_enum, default_value_t = MapKindFilter::All)]
        kind: MapKindFilter,
    },
    Validate {
        #[arg(long)]
        database: PathBuf,
    },
    Link {
        #[arg(long)]
        database: PathBuf,
        #[arg(long)]
        source: String,
        #[arg(long)]
        target: String,
        #[arg(long, value_enum)]
        kind: LinkKind,
        #[arg(long)]
        write: bool,
    },
    Unlink {
        #[arg(long)]
        database: PathBuf,
        #[arg(long)]
        source: String,
        #[arg(long)]
        target: String,
        #[arg(long, value_enum)]
        kind: LinkKind,
        #[arg(long)]
        write: bool,
    },
    Serve {
        #[arg(long)]
        database: PathBuf,
        #[arg(long, default_value = "127.0.0.1:8765")]
        bind: SocketAddr,
    },
}

#[tokio::main]
async fn main() -> Result<()> {
    match Arguments::parse().command {
        Command::Info { database: path } => {
            let connection = database::open_database(&path, false)?;
            print_json(&database::database_info(&connection, &path)?)
        }
        Command::List {
            database: path,
            limit,
            offset,
        } => {
            let connection = database::open_database(&path, false)?;
            print_json(&database::list_documents(&connection, limit, offset)?)
        }
        Command::Search {
            database: path,
            query,
            limit,
        } => {
            let connection = database::open_database(&path, false)?;
            print_json(&database::search_documents(&connection, &query, limit)?)
        }
        Command::Read { database: path, id } => {
            let connection = database::open_database(&path, false)?;
            print_json(&database::read_document(&connection, &id)?)
        }
        Command::Graph {
            database: path,
            anchor,
            depth,
            direction,
            kind,
        } => {
            let connection = database::open_database(&path, false)?;
            let graph = KnowledgeGraph::from_connection(&connection)?;
            let anchor = graph.resolve_anchor(&anchor)?;
            print_json(&graph.local_view(&anchor, depth, direction, kind)?)
        }
        Command::Validate { database: path } => {
            let connection = database::open_database(&path, false)?;
            let graph = KnowledgeGraph::from_connection(&connection)?;
            print_json(&graph.validation_report())
        }
        Command::Link {
            database: path,
            source,
            target,
            kind,
            write,
        } => {
            ensure!(
                write,
                "Link modifies SI local maps; pass --write to confirm"
            );
            let mut connection = database::open_database(&path, true)?;
            print_json(&link_documents(&mut connection, &source, &target, kind)?)
        }
        Command::Unlink {
            database: path,
            source,
            target,
            kind,
            write,
        } => {
            ensure!(
                write,
                "Unlink modifies SI local maps; pass --write to confirm"
            );
            let mut connection = database::open_database(&path, true)?;
            print_json(&unlink_documents(&mut connection, &source, &target, kind)?)
        }
        Command::Serve {
            database: path,
            bind,
        } => server::serve(path, bind).await,
    }
}

fn print_json(value: &impl Serialize) -> Result<()> {
    serde_json::to_writer_pretty(std::io::stdout().lock(), value)?;
    println!();
    Ok(())
}
