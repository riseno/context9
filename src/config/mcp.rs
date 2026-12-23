use laravel::config::Section;

#[derive(Debug, Clone, Section)]
pub struct Mcp {
    /// Browser origins, besides `APP_URL`'s, that may call `/mcp`.
    #[env("MCP_ALLOWED_ORIGINS", separator = ",")]
    pub allowed_origins: Vec<String>,
}
