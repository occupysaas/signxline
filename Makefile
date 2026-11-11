.PHONY: dev test test-pg lint deny

PG_CONTAINER := signxline-test-pg
PG_PORT ?= 55432
PG_URL := postgres://postgres:signxline@127.0.0.1:$(PG_PORT)/postgres

# Run the server with the development configuration.
dev:
	cargo run -p signxline -- serve --config examples/dev.yaml

# Run all tests. PostgreSQL tests are skipped unless SIGNXLINE_TEST_PG_URL is set.
test:
	cargo test --workspace

# Run all tests, including PostgreSQL ones, against a throwaway postgres:15.
test-pg:
	@docker rm -f $(PG_CONTAINER) >/dev/null 2>&1 || true
	docker run --rm -d --name $(PG_CONTAINER) -e POSTGRES_PASSWORD=signxline \
		-p 127.0.0.1:$(PG_PORT):5432 postgres:15
	@trap 'docker stop $(PG_CONTAINER) >/dev/null' EXIT; \
	until docker exec $(PG_CONTAINER) pg_isready -U postgres >/dev/null 2>&1; do sleep 1; done; \
	SIGNXLINE_TEST_PG_URL=$(PG_URL) cargo test --workspace

lint:
	cargo fmt --check
	cargo clippy --workspace --all-targets -- -D warnings

deny:
	cargo deny check
