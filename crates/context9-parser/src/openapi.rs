//! OpenAPI 3.0 and 3.1 specs, JSON or YAML: snippets for each operation. Only `$ref`s inside
//! the document are followed; nothing is fetched.

use serde_json::Value;
use serde_saphyr::{Error as YamlError, alias_limits, budget, options};

use crate::{ParseOptions, ParsedDoc, Snippet, SnippetKind, cap_snippets, clean, slug};

const METHODS: [&str; 8] = ["get", "put", "post", "delete", "options", "head", "patch", "trace"];
const MAX_OPERATIONS: usize = 2000;
/// Parameters listed for one operation; telling overrides apart is quadratic in their number.
const MAX_PARAMETERS: usize = 100;
/// `$ref` hops followed in a row, and the depth of a schema's property list.
const MAX_DEPTH: usize = 6;
const MAX_SCHEMA_CHARS: usize = 4000;
/// Schemas visited for one operation's property lists. A schema reached along many paths is
/// visited once per path, so without this a few shared `$ref`s take exponential time.
const MAX_SCHEMA_VISITS: usize = 1000;
const MAX_EXAMPLES: usize = 2;
const EXTERNAL: &str = "(external reference omitted)";
const UNRESOLVED: &str = "(unresolved reference)";

pub struct OpenapiInfo {
    pub title: String,
    pub description: Option<String>,
    pub version: String,
}

/// The spec's `info`, or what keeps it from being read.
pub fn openapi_info(source: &str) -> Result<OpenapiInfo, String> {
    let spec = load(source)?;
    let info = &spec["info"];
    Ok(OpenapiInfo {
        title: scalar(&info["title"]).unwrap_or_default(),
        description: scalar(&info["description"]),
        version: scalar(&info["version"]).unwrap_or_default(),
    })
}

pub fn parse_openapi(source: &str, _options: &ParseOptions) -> ParsedDoc {
    let Ok(spec) = load(source) else {
        return ParsedDoc {
            title: None,
            snippets: Vec::new(),
        };
    };
    let server = spec["servers"][0]["url"]
        .as_str()
        .unwrap_or_default()
        .trim_end_matches('/');
    let mut snippets = Vec::new();
    let mut operations = 0;
    for (path, item) in spec["paths"].as_object().into_iter().flatten() {
        let Ok(item) = deref(&spec, item) else { continue };
        for (method, operation) in item.as_object().into_iter().flatten() {
            if !METHODS.contains(&method.as_str()) {
                continue;
            }
            operations += 1;
            if operations <= MAX_OPERATIONS {
                let operation = Operation {
                    spec: &spec,
                    server,
                    path,
                    method,
                    item,
                    operation,
                };
                snippets.extend(operation.snippets());
            }
        }
    }
    if operations > MAX_OPERATIONS {
        snippets.push(snippet(
            SnippetKind::Info,
            "More operations",
            String::new(),
            format!("{} more operations were not indexed.", operations - MAX_OPERATIONS),
        ));
    }
    cap_snippets(ParsedDoc {
        title: scalar(&spec["info"]["title"]),
        snippets,
    })
}

/// JSON, else YAML with aliases refused (a few lines of them expand to gigabytes), of a 3.x spec.
/// The YAML budgets hold a typical spec (about 12 nodes per 100 bytes) at the 5 MB spec cap.
fn load(source: &str) -> Result<Value, String> {
    let spec = match serde_json::from_str::<Value>(source) {
        Ok(spec) => spec,
        Err(_) => {
            let options = options! {
                budget: budget! { max_nodes: 2_000_000, max_events: 8_000_000 },
                alias_limits: alias_limits! { max_total_replayed_events: 0 },
            };
            serde_saphyr::from_str_with_options::<Value>(source, options).map_err(|error| {
                match error.without_snippet() {
                    YamlError::AliasReplayLimitExceeded { .. } => "YAML anchors and aliases are not supported",
                    _ if error.budget_breach().is_some() => "spec is too large to index",
                    _ => "not valid JSON or YAML",
                }
                .to_owned()
            })?
        }
    };
    let version = spec["openapi"].as_str().unwrap_or_default();
    let mut parts = version.split('.');
    if parts.next() != Some("3") || !matches!(parts.next(), Some("0" | "1")) {
        return Err("only OpenAPI 3.x is supported".to_owned());
    }
    Ok(spec)
}

/// Follows `$ref`s inside the document, at most `MAX_DEPTH` in a row.
fn deref<'a>(spec: &'a Value, mut value: &'a Value) -> Result<&'a Value, &'static str> {
    for _ in 0..=MAX_DEPTH {
        let Some(reference) = value.get("$ref").and_then(Value::as_str) else {
            return Ok(value);
        };
        let pointer = reference.strip_prefix('#').ok_or(EXTERNAL)?;
        value = spec.pointer(pointer).ok_or(UNRESOLVED)?;
    }
    Err(UNRESOLVED)
}

struct Operation<'a> {
    spec: &'a Value,
    server: &'a str,
    path: &'a str,
    method: &'a str,
    item: &'a Value,
    operation: &'a Value,
}

impl<'a> Operation<'a> {
    fn snippets(&self) -> Vec<Snippet> {
        let title = format!("{} {}", self.method.to_uppercase(), self.path);
        let summary = text(&self.operation["summary"]);
        let parameters = self.parameters();
        let body = self.media(&self.operation["requestBody"]);
        let mut schemas = SchemaList::new(self.spec);

        let mut sections = vec![text(&self.operation["description"])];
        sections.push(parameter_table(&parameters));
        if let Some((body, content_type, _)) = &body {
            let kind = type_name(&body["schema"]);
            let mut section = format!("**Request body** ({content_type}): {kind}\n\n");
            schemas.write(&body["schema"], 0, &mut section);
            sections.push(section);
        }
        sections.push(self.responses(&mut schemas));
        let content = sections
            .iter()
            .map(|section| section.trim_end())
            .filter(|section| !section.is_empty())
            .collect::<Vec<_>>()
            .join("\n\n");

        let anchor = Some(slug(&format!("{}-{}", self.method, self.path)));
        let info = snippet(SnippetKind::Info, &title, summary.clone(), content);
        let body_example = body.as_ref().and_then(|(_, _, example)| *example);
        let mut code = snippet(
            SnippetKind::Code,
            &title,
            summary,
            curl(self.server, self.method, self.path, &parameters, body_example),
        );
        code.language = Some("bash".to_owned());
        let mut snippets = vec![info, code];
        for (label, example) in self.examples(body_example) {
            let json = serde_json::to_string_pretty(example).unwrap_or_default();
            let mut example = snippet(SnippetKind::Code, &title, label, json);
            example.language = Some("json".to_owned());
            snippets.push(example);
        }
        for snippet in &mut snippets {
            snippet.anchor.clone_from(&anchor);
            snippet.code = (snippet.kind == SnippetKind::Code).then(|| snippet.content.clone());
        }
        snippets
    }

    /// The path item's parameters, then the operation's, which override one of the same name
    /// and location; the first `MAX_PARAMETERS` of them. An unresolvable one is kept as the reason.
    fn parameters(&self) -> Vec<Result<&'a Value, &'static str>> {
        let all: Vec<_> = [&self.item["parameters"], &self.operation["parameters"]]
            .into_iter()
            .filter_map(Value::as_array)
            .flatten()
            .take(MAX_PARAMETERS)
            .map(|parameter| deref(self.spec, parameter))
            .collect();
        fn key<'v>(parameter: &Result<&'v Value, &str>) -> Option<(Option<&'v str>, Option<&'v str>)> {
            let parameter = parameter.as_ref().ok()?;
            Some((parameter["name"].as_str(), parameter["in"].as_str()))
        }
        all.iter()
            .enumerate()
            .filter(|(index, parameter)| {
                key(parameter).is_none() || !all[index + 1..].iter().any(|later| key(later) == key(parameter))
            })
            .map(|(_, parameter)| *parameter)
            .collect()
    }

    /// The JSON media type of a request body or response (else the first), its content type and
    /// its first example.
    fn media(&self, holder: &'a Value) -> Option<(&'a Value, &'a str, Option<&'a Value>)> {
        let content = deref(self.spec, holder).ok()?["content"].as_object()?;
        let (content_type, media) = content
            .iter()
            .find(|(content_type, _)| content_type.contains("json"))
            .or_else(|| content.iter().next())?;
        let example = media.get("example").or_else(|| {
            let (_, first) = media["examples"].as_object()?.iter().next()?;
            deref(self.spec, first).ok()?.get("value")
        });
        Some((media, content_type.as_str(), example))
    }

    fn responses(&self, schemas: &mut SchemaList<'a>) -> String {
        let Some(responses) = self.operation["responses"].as_object().filter(|map| !map.is_empty()) else {
            return String::new();
        };
        let mut out = "**Responses**\n\n".to_owned();
        for (status, response) in responses {
            match deref(self.spec, response) {
                Ok(response) => {
                    out.push_str(&format!("- {status}: {}", one_line(&response["description"])));
                    match self.media(response) {
                        Some((media, _, _)) if status.starts_with('2') => {
                            out.push_str(&format!(" ({})\n", type_name(&media["schema"])));
                            schemas.write(&media["schema"], 1, &mut out);
                        }
                        _ => out.push('\n'),
                    }
                }
                Err(reason) => out.push_str(&format!("- {status}: {reason}\n")),
            }
        }
        out
    }

    /// The request body's example, then the responses', at most `MAX_EXAMPLES`.
    fn examples(&self, body: Option<&'a Value>) -> Vec<(String, &'a Value)> {
        let mut examples: Vec<(String, &'a Value)> = body
            .map(|body| ("Example request body".to_owned(), body))
            .into_iter()
            .collect();
        for (status, response) in self.operation["responses"].as_object().into_iter().flatten() {
            if let Ok(response) = deref(self.spec, response)
                && let Some((_, _, Some(example))) = self.media(response)
            {
                examples.push((format!("Example {status} response"), example));
            }
        }
        examples.truncate(MAX_EXAMPLES);
        examples
    }
}

fn parameter_table(parameters: &[Result<&Value, &'static str>]) -> String {
    if parameters.is_empty() {
        return String::new();
    }
    let mut out =
        "**Parameters**\n\n| Name | In | Required | Type | Description |\n| --- | --- | --- | --- | --- |\n".to_owned();
    for parameter in parameters {
        let row = match parameter {
            Ok(parameter) => [
                one_line(&parameter["name"]),
                one_line(&parameter["in"]),
                (if parameter["required"] == true { "yes" } else { "no" }).to_owned(),
                type_name(&parameter["schema"]),
                one_line(&parameter["description"]),
            ],
            Err(reason) => [
                (*reason).to_owned(),
                String::new(),
                String::new(),
                String::new(),
                String::new(),
            ],
        };
        let cells: Vec<String> = row.iter().map(|cell| cell.replace('|', "\\|")).collect();
        out.push_str(&format!("| {} |\n", cells.join(" | ")));
    }
    out
}

/// Schemas' properties as nested lists, with each named schema expanded once per branch, within
/// one budget of `MAX_SCHEMA_VISITS`.
struct SchemaList<'a> {
    spec: &'a Value,
    /// The `$ref`s being expanded, outermost first.
    expanding: Vec<&'a str>,
    visits: usize,
}

impl<'a> SchemaList<'a> {
    fn new(spec: &'a Value) -> Self {
        Self {
            spec,
            expanding: Vec::new(),
            visits: 0,
        }
    }

    fn write(&mut self, schema: &'a Value, depth: usize, out: &mut String) {
        let start = out.len();
        self.properties(schema, depth, start, out);
    }

    fn properties(&mut self, schema: &'a Value, depth: usize, start: usize, out: &mut String) {
        if depth >= MAX_DEPTH || out.len() - start > MAX_SCHEMA_CHARS || self.visits >= MAX_SCHEMA_VISITS {
            return;
        }
        self.visits += 1;
        let reference = schema.get("$ref").and_then(Value::as_str);
        if reference.is_some_and(|reference| self.expanding.contains(&reference)) {
            return;
        }
        let Ok(resolved) = deref(self.spec, schema) else {
            return;
        };
        self.expanding.extend(reference);
        for part in resolved["allOf"].as_array().into_iter().flatten() {
            self.properties(part, depth, start, out);
        }
        if resolved.get("items").is_some() {
            self.properties(&resolved["items"], depth, start, out);
        }
        let required = resolved["required"].as_array();
        for (name, property) in resolved["properties"].as_object().into_iter().flatten() {
            if out.len() - start > MAX_SCHEMA_CHARS {
                out.push_str(&format!("{}- …\n", "  ".repeat(depth)));
                break;
            }
            let is_required = required.is_some_and(|required| required.iter().any(|item| item == name.as_str()));
            out.push_str(&format!(
                "{}- {name}: {}{}",
                "  ".repeat(depth),
                type_name(property),
                if is_required { ", required" } else { "" },
            ));
            match deref(self.spec, property).map(|property| one_line(&property["description"])) {
                Ok(description) if !description.is_empty() => out.push_str(&format!(". {description}\n")),
                _ => out.push('\n'),
            }
            self.properties(property, depth + 1, start, out);
        }
        if reference.is_some() {
            self.expanding.pop();
        }
    }
}

/// `Pet`, `array of Pet`, `string (date-time)`, `string, one of: a, b`.
fn type_name(schema: &Value) -> String {
    if let Some(reference) = schema.get("$ref").and_then(Value::as_str) {
        return match reference.strip_prefix("#/") {
            Some(pointer) => pointer.rsplit('/').next().unwrap_or(pointer).to_owned(),
            None => EXTERNAL.to_owned(),
        };
    }
    let mut name = match &schema["type"] {
        Value::String(kind) if kind == "array" => format!("array of {}", type_name(&schema["items"])),
        Value::String(kind) => kind.clone(),
        // 3.1 allows a list of types.
        Value::Array(kinds) => kinds.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(" or "),
        _ => ["oneOf", "anyOf", "allOf"]
            .into_iter()
            .find_map(|key| schema[key].as_array())
            .map(|parts| {
                let names: Vec<String> = parts.iter().take(10).map(type_name).collect();
                names.join(" or ")
            })
            .unwrap_or_else(|| {
                if schema.get("properties").is_some() {
                    "object"
                } else {
                    "any"
                }
                .to_owned()
            }),
    };
    if let Some(format) = schema["format"].as_str().and_then(|format| clean(format, 50)) {
        name.push_str(&format!(" ({format})"));
    }
    if let Some(values) = schema["enum"].as_array() {
        let values: Vec<String> = values.iter().take(10).map(one_line).collect();
        name.push_str(&format!(", one of: {}", values.join(", ")));
    }
    name
}

/// A `curl` call to the first server, with the required query parameters and the example body.
fn curl(server: &str, method: &str, path: &str, parameters: &[Result<&Value, &str>], body: Option<&Value>) -> String {
    let query: Vec<String> = parameters
        .iter()
        .filter_map(|parameter| parameter.ok())
        .filter(|parameter| parameter["in"] == "query" && parameter["required"] == true)
        .map(|parameter| {
            let name = one_line(&parameter["name"]);
            let value = [
                &parameter["example"],
                &parameter["schema"]["example"],
                &parameter["schema"]["default"],
            ]
            .into_iter()
            .find_map(scalar)
            .unwrap_or_else(|| format!("{{{name}}}"));
            format!("{name}={value}")
        })
        .collect();
    let mut url = format!("{server}{path}");
    if !query.is_empty() {
        url = format!("{url}?{}", query.join("&"));
    }
    let mut lines = vec![format!("curl -X {} \"{url}\"", method.to_uppercase())];
    if let Some(body) = body {
        lines.push("  -H \"Content-Type: application/json\"".to_owned());
        lines.push(format!("  -d '{}'", body.to_string().replace('\'', r"'\''")));
    }
    lines.join(" \\\n")
}

fn snippet(kind: SnippetKind, title: &str, description: String, content: String) -> Snippet {
    Snippet {
        kind,
        title: title.to_owned(),
        description,
        language: None,
        code: None,
        content,
        token_count: 0,
        anchor: None,
    }
}

/// A string, number or boolean as text.
fn scalar(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => Some(text.clone()),
        Value::Number(_) | Value::Bool(_) => Some(value.to_string()),
        _ => None,
    }
}

fn text(value: &Value) -> String {
    value.as_str().unwrap_or_default().trim().to_owned()
}

/// A scalar on one line of at most 200 characters, for lists and table cells.
fn one_line(value: &Value) -> String {
    scalar(value).and_then(|text| clean(&text, 200)).unwrap_or_default()
}
