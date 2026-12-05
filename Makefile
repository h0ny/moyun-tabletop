.PHONY: start dev check test lint build docker-up docker-postgres docker-down

start:
	./scripts/start.sh

check:
	./scripts/check.sh

test:
	cd server && cargo test --features fast-test-hash

lint:
	cd server && cargo clippy --all-targets -- -D warnings
	cd web && npm run lint

build:
	cd web && npm ci && npm run build
	cd server && cargo build --release

docker-up:
	docker compose up -d --build

docker-postgres:
	docker compose --profile postgres up -d --build

docker-down:
	docker compose --profile postgres down
