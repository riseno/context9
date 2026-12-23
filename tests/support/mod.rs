#![allow(dead_code, reason = "each test file uses some of these")]

pub mod git;

use laravel::http::client::{self, HttpFake, Request};
use serde_json::{Value, json};

pub const MIT: &str =
    "MIT License\n\nPermission is hereby granted, free of charge, to any person obtaining a copy\nof this software...";

/// Answers every embeddings request with one 768-dimensional vector per input.
pub fn fake_embeddings() -> HttpFake {
    client::fake().with("*/embeddings", |request: &Request| {
        let inputs = request.data()["input"].as_array().map_or(0, Vec::len);
        let data: Vec<Value> = (0..inputs)
            .map(|index| json!({ "index": index, "embedding": vec![0.1; 768] }))
            .collect();
        json!({ "data": data })
    })
}
