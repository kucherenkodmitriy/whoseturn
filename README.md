# WhoseTurn

An assignment engine: a small service that decides which assignee gets which work item, and records why.

It is a learning project for logging and debugging concurrent systems. It is built with Rust, axum, sqlx and PostgreSQL.

Status: early. The design is in [docs/DESIGN.md](docs/DESIGN.md). Nothing runs yet beyond a stub.

## Build and test

```sh
cargo build
cargo test
```

Setup, run and database commands will be added here as the pieces land.

## License

MIT. See [LICENSE](LICENSE).
