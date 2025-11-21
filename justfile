set dotenv-load := false
set shell := ["/bin/sh", "-cu"]

# Build the native desktop binary in release mode
build-native:
	cargo build --release

# Run the native desktop app (debug profile)
run-native:
	cargo run

# Build the WebAssembly bundle via trunk (release)
build-wasm:
	rustup target add wasm32-unknown-unknown
	mkdir -p dist pkg
	trunk build --release=true

# Serve the WebAssembly app locally with hot reload
serve-wasm:
	rustup target add wasm32-unknown-unknown
	mkdir -p dist pkg
	trunk serve --release=true
