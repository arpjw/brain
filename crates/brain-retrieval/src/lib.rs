//! Hard-scoped lexical retrieval, multi-signal ranking, and budgeted context assembly.

pub mod context;
pub mod search;

pub use context::{
    ContextItem, ContextPackage, ContextRequest, ContextSection, assemble_context, estimate_tokens,
};
pub use search::{SearchHit, SearchQuery, SearchResponse, sanitize_fts5_query, search_memories};
