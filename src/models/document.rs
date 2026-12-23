use laravel::model::{BelongsTo, Faker, IntoCreate, create, factory, model};

use crate::models::LibraryVersion;

#[model]
pub struct Document {
    pub id: u64,
    pub library_version_id: u64,
    pub generation: i32,
    /// Relative to the repository root, `/`-separated.
    pub path: String,
    pub kind: String,
    pub content_hash: String,
    pub bytes: i64,
    pub title: Option<String>,

    #[belongs_to]
    pub library_version: BelongsTo<LibraryVersion>,
}

#[factory(Document)]
pub struct DocumentFactory;

impl DocumentFactory {
    fn definition(fake: &mut Faker) -> impl IntoCreate<Document> {
        create!(Document {
            library_version: LibraryVersion::factory(),
            generation: 0,
            path: format!("docs/{}.md", fake.unique().slug()),
            kind: "md",
            content_hash: fake.alphanumeric(64),
            bytes: 100,
        })
    }
}
