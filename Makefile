BIN_NAME := rxlsx-viewer
PREFIX ?= $(HOME)/.local
BINDIR := $(PREFIX)/bin
APPDIR := $(PREFIX)/share/applications
ICONDIR := $(PREFIX)/share/icons/hicolor/scalable/apps
DESKTOP_FILE := $(BIN_NAME).desktop
ICON_FILE := $(BIN_NAME).svg

MIME_TYPES := \
	application/vnd.openxmlformats-officedocument.spreadsheetml.sheet \
	application/vnd.ms-excel.sheet.macroEnabled.12 \
	application/vnd.ms-excel.sheet.binary.macroEnabled.12 \
	application/vnd.ms-excel \
	application/vnd.oasis.opendocument.spreadsheet

.PHONY: all build install set-default uninstall clean

all: build

build:
	cargo build --release

install: build
	install -d "$(BINDIR)" "$(APPDIR)" "$(ICONDIR)"
	install -m 755 "target/release/$(BIN_NAME)" "$(BINDIR)/$(BIN_NAME)"
	install -m 644 "assets/logo.svg" "$(ICONDIR)/$(ICON_FILE)"
	install -m 644 "$(DESKTOP_FILE)" "$(APPDIR)/$(DESKTOP_FILE)"
	-update-desktop-database "$(APPDIR)" 2>/dev/null || true
	-gtk-update-icon-cache -f -t "$(PREFIX)/share/icons/hicolor" 2>/dev/null || true

set-default:
	@for mime in $(MIME_TYPES); do \
		xdg-mime default "$(DESKTOP_FILE)" "$$mime"; \
		echo "Default set: $$mime -> $(DESKTOP_FILE)"; \
	done
	-update-desktop-database "$(APPDIR)" 2>/dev/null || true

uninstall:
	rm -f "$(BINDIR)/$(BIN_NAME)" "$(APPDIR)/$(DESKTOP_FILE)" "$(ICONDIR)/$(ICON_FILE)"
	-update-desktop-database "$(APPDIR)" 2>/dev/null || true
	-gtk-update-icon-cache -f -t "$(PREFIX)/share/icons/hicolor" 2>/dev/null || true

clean:
	cargo clean
