# Use `just` with no args to list recipes
default:
    @just --list

ext_dir := "editors/vscode"

bin_dap := "ys-dap"
bin_lsp := "ys-lsp"

ext_name := "ys-lang"

rust:
    cargo build --release
    mkdir -p {{ext_dir}}/bin
    cp target/release/{{bin_dap}} target/release/{{bin_lsp}} {{ext_dir}}/bin/

# Install JS deps and compile the extension's TypeScript
ext:
    cd {{ext_dir}} && npm ci && npm run compile

build: rust ext

package: build
    cp LICENSE {{ext_dir}}/LICENSE
    cd {{ext_dir}} && npx @vscode/vsce package --out {{ext_name}}.vsix

dev:
    cargo build -p ys-cli
    cd {{ext_dir}} && npm run compile

install-ext: package
    cd {{ext_dir}} && code --install-extension {{ext_name}}.vsix
