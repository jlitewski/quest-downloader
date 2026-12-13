PREFIX ?= /usr/local
DESTDIR ?=

BINDIR   := $(DESTDIR)$(PREFIX)/bin
APPDIR   := $(DESTDIR)$(PREFIX)/share/applications
ICONDIR  := $(DESTDIR)$(PREFIX)/share/icons/hicolor/512x512/apps

.PHONY: build install uninstall clean

build:
	cargo build --release

target/release/QD:
	cargo build --release

install: target/release/QD
	install -Dm755 target/release/QD $(BINDIR)/qd
	install -Dm644 installer/qd.desktop $(APPDIR)/qd.desktop
	install -Dm644 assets/icon-512.png $(ICONDIR)/qd.png
ifeq ($(DESTDIR),)
	-gtk-update-icon-cache -q -t $(PREFIX)/share/icons/hicolor 2>/dev/null || true
	-update-desktop-database -q $(APPDIR) 2>/dev/null || true
endif

uninstall:
	rm -f $(BINDIR)/qd $(APPDIR)/qd.desktop $(ICONDIR)/qd.png
ifeq ($(DESTDIR),)
	-gtk-update-icon-cache -q -t $(PREFIX)/share/icons/hicolor 2>/dev/null || true
	-update-desktop-database -q $(APPDIR) 2>/dev/null || true
endif

clean:
	cargo clean
