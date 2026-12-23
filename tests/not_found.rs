use laravel::testing::prelude::*;

#[laravel::test]
async fn unknown_paths_answer_a_json_404(app: Application) {
    for path in [
        "/.well-known/oauth-protected-resource",
        "/.well-known/oauth-protected-resource/mcp",
        "/.well-known/oauth-authorization-server",
        "/.well-known/openid-configuration",
        "/api/v9/nothing",
        "/mcp/nothing",
    ] {
        app.get(path).await.assert_not_found().assert_exact_json(json!({
            "error": "not_found",
            "message": "Endpoint not found. Use /mcp for MCP protocol communication.",
        }));
    }
}
