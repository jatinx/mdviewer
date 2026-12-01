# mdview: common tasks.
#
#   make install     build and install mdview + the `mdview` terminal command
#                    macOS: /Applications/mdview.app   Linux: ~/.local (binary, menu entry, icon)
#   make uninstall   remove what `make install` added (settings are kept)
#   make run         run a release build from the source tree (ARGS="file.md" to pass args)
#   make test        unit tests
#   make lint        clippy with warnings as errors
#   make bundle      macOS only: just build target/release/bundle/mdview.app
#   make icons       macOS only: regenerate assets/ icons from assets/icon.svg
#
# Locations can be overridden, e.g. `make install APPDIR=~/Applications BINDIR=~/.local/bin`.
# Windows: no make needed. `cargo build --release` gives target\release\mdview.exe.

OS      := $(shell uname -s)
APP     := mdview.app
BUNDLE  := target/release/bundle/$(APP)
APPDIR  ?= /Applications
# First writable directory on the usual PATH locations.
BINDIR  ?= $(firstword $(foreach d,/opt/homebrew/bin /usr/local/bin $(HOME)/.local/bin,$(shell [ -d $(d) ] && [ -w $(d) ] && echo $(d))))
# Linux install layout (XDG, per user).
LIBDIR   ?= $(HOME)/.local/lib/mdview
SHAREDIR ?= $(HOME)/.local/share

.PHONY: all build bundle icons install uninstall run test lint clean

all: build

build:
	cargo build --release

bundle:
	./scripts/bundle-macos.sh

icons:
	./scripts/make-icons.sh

test:
	cargo test --release

lint:
	cargo clippy --release --all-targets -- -D warnings

run:
	cargo run --release -- $(ARGS)

clean:
	cargo clean

ifeq ($(OS),Darwin)

install: bundle
	@test -n "$(APPDIR)" || { echo "APPDIR is empty"; exit 1; }
	@test -n "$(BINDIR)" || { echo "No writable bin directory found; pass BINDIR=..."; exit 1; }
	rm -rf "$(APPDIR)/$(APP)"
	cp -R "$(BUNDLE)" "$(APPDIR)/"
	@# The launcher points at the installed app, so write it with the real APPDIR.
	sed 's#^BIN=.*#BIN="$(APPDIR)/$(APP)/Contents/MacOS/mdview"#' scripts/mdview > "$(BINDIR)/mdview"
	chmod 755 "$(BINDIR)/mdview"
	@echo ""
	@echo "Installed $(APPDIR)/$(APP) and $(BINDIR)/mdview"
	@if pgrep -f "$(APP)/Contents/MacOS/mdview" >/dev/null; then \
		echo "Note: mdview is running; quit and reopen it to use the new version."; fi

uninstall:
	@test -n "$(APPDIR)" || { echo "APPDIR is empty"; exit 1; }
	rm -rf "$(APPDIR)/$(APP)"
	@if [ -n "$(BINDIR)" ]; then rm -f "$(BINDIR)/mdview"; fi
	@echo "Removed mdview (settings in ~/Library/Application Support/mdview were kept)."

else ifeq ($(OS),Linux)

BINDIR := $(HOME)/.local/bin

install: build
	install -d "$(LIBDIR)" "$(BINDIR)" "$(SHAREDIR)/applications" "$(SHAREDIR)/icons/hicolor/256x256/apps"
	install -m 755 target/release/mdview "$(LIBDIR)/mdview"
	sed 's#^BIN=.*#BIN="$(LIBDIR)/mdview"#' scripts/mdview > "$(BINDIR)/mdview"
	chmod 755 "$(BINDIR)/mdview"
	install -m 644 assets/icon-256.png "$(SHAREDIR)/icons/hicolor/256x256/apps/mdview.png"
	sed 's#@BIN@#$(LIBDIR)/mdview#' scripts/mdview.desktop > "$(SHAREDIR)/applications/mdview.desktop"
	@echo ""
	@echo "Installed $(LIBDIR)/mdview, $(BINDIR)/mdview and a menu entry."
	@echo "Make sure $(BINDIR) is on your PATH."

uninstall:
	rm -f "$(LIBDIR)/mdview" "$(BINDIR)/mdview" \
	      "$(SHAREDIR)/applications/mdview.desktop" \
	      "$(SHAREDIR)/icons/hicolor/256x256/apps/mdview.png"
	-rmdir "$(LIBDIR)" 2>/dev/null
	@echo "Removed mdview (settings in ~/.config/mdview were kept)."

else

install uninstall:
	@echo "make $@ supports macOS and Linux. On Windows run: cargo build --release"
	@echo "and copy target\\release\\mdview.exe wherever you like."
	@exit 1

endif
