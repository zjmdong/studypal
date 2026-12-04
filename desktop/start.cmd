@echo off
cd /d "%~dp0.."
cargo run --quiet --locked --manifest-path desktop\Cargo.toml
if errorlevel 1 pause
