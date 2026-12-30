//! The API contract (#312): every `/api` route with its method, a summary
//! and the token scope it needs, served as OpenAPI 3.1 at
//! `/api/openapi.json` (and `/api/v1/openapi.json`). A test checks the
//! table against the routes in the source, both ways.
//!
//! `/api/v1/...` is the versioned prefix; `/api/...` stays as an alias.

mod document;

pub(crate) use document::{document, serve};

mod admin;
mod agents;
mod alerts;
mod board;
mod decisions;
mod features;
mod lists;
mod people;
mod projects;
mod releases;
mod rules;
mod uptime;

/// `(method, path, scope, summary)` of an API route.
type Route = (&'static str, &'static str, &'static str, &'static str);

/// Every API route, by theme. A new route goes in the file of its theme.
const TABLES: &[&[Route]] = &[
    admin::ROUTES,
    agents::ROUTES,
    alerts::ROUTES,
    board::ROUTES,
    decisions::ROUTES,
    features::ROUTES,
    lists::ROUTES,
    people::ROUTES,
    projects::ROUTES,
    releases::ROUTES,
    rules::ROUTES,
    uptime::ROUTES,
];
