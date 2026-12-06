.PHONY: start dev check test lint build docker-up docker-postgres docker-down

start:
	./scripts/start.sh

dev:
	cd web && npm run dev & cd server && cargo run --locked

check:
	./scripts/check.sh

test:
	cd server && cargo test --locked --features fast-test-hash

lint:
	cd server && cargo clippy --all-targets --all-features --locked -- -D warnings
	cd web && npm run lint

build:
	cd web && npm ci && npm run build
	cd server && cargo build --release --locked

docker-up:
	docker compose --profile sqlite up -d --build

docker-postgres:
	docker compose --profile postgres up -d --build

docker-down:
	docker compose --profile sqlite --profile postgres down
