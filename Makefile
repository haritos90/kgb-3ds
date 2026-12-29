APP_ID  := kgb
RELEASE_REPO ?= haritos90/kgb-3ds
export RELEASE_REPO
VERSION := $(shell sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n1)
MAJOR   := $(word 1,$(subst ., ,$(VERSION)))
MINOR   := $(word 2,$(subst ., ,$(VERSION)))
MICRO   := $(word 3,$(subst ., ,$(VERSION)))
# The title version packs 6, 6 and 4 bits; makerom 0.19.0 loses the middle.
ifneq ($(shell [ $(MAJOR) -le 63 ] && [ $(MINOR) -le 63 ] && [ $(MICRO) -le 15 ] && echo ok),ok)
$(error version $(VERSION) does not pack: major and minor 63 at most, patch 15 at most)
endif
TITLE_VERSION := $(shell expr $(MAJOR) \* 1024 + $(MINOR) \* 16 + $(MICRO))
ELF     := target/armv6k-nintendo-3ds/release/app.elf
META    := app/meta
OUT     := out
WEB     := server/web
# Deno keeps its cache in the build folder; its runtime rules miss browsers.
DENO       := DENO_DIR=target/deno DENO_NO_UPDATE_CHECK=1 NO_COLOR=1
DENO_RULES := --rules-exclude=no-window,no-window-prefix
ZIP     := $(APP_ID)-$(VERSION).zip
ZIPPED  := $(APP_ID).3dsx $(APP_ID).cia LICENSE README.md THIRD-PARTY.md build-info.txt
export PATH := $(DEVKITPRO)/tools/bin:$(DEVKITARM)/bin:$(PATH)
# Recipes find the repository by folder, whoever started make.
unexport GIT_DIR GIT_WORK_TREE GIT_INDEX_FILE GIT_PREFIX GIT_COMMON_DIR GIT_OBJECT_DIRECTORY GIT_IMPLICIT_WORK_TREE
# The binary names no builder's folders: crates, std and this tree.
CARGO_HOME ?= $(HOME)/.cargo
RUST_SOURCE = $(shell rustc --print sysroot)/lib/rustlib/src/rust
RUST_COMMIT = $(shell rustc -vV | sed -n 's/^commit-hash: //p')
REMAP = --remap-path-prefix=$(CURDIR)=. --remap-path-prefix=$(CARGO_HOME)=/cargo \
	--remap-path-prefix=$(RUST_SOURCE)=/rustc/$(RUST_COMMIT)
# Zip entries take the commit's time, so equal trees zip alike.
STAMP = $(shell TZ=UTC0 git log -1 --format=%cd --date=format-local:%Y%m%d%H%M.%S 2>/dev/null)
# The commit's time: no certificate that ended before it passes.
EPOCH = $(shell git log -1 --format=%ct 2>/dev/null)
# Fixed so commits reuse the bindings; lint builds never ship.
CHECK_EPOCH = 0

.PHONY: all elf verify-elf 3dsx cia qr dist package verify-package sign test check check-host check-tools check-scripts check-app hooks version clean

all: package

# Without the old program, a build that lands elsewhere stops here.
elf:
	rm -f $(ELF)
	SOURCE_DATE_EPOCH=$(EPOCH) RUSTFLAGS="$(strip $(RUSTFLAGS) -D warnings $(REMAP))" cargo 3ds build --release --locked -p app
	$(MAKE) --no-print-directory verify-elf

verify-elf:
	python3 -I -B tools/check_stacks.py --elf $(ELF) --rsf $(META)/app.rsf
	python3 -I -B tools/check_binary.py --elf $(ELF) --rsf $(META)/app.rsf --version $(VERSION)

# The names come from here, so a change here rebuilds it.
$(OUT)/$(APP_ID).smdh: $(META)/icon.png Makefile
	@mkdir -p $(OUT)
	smdhtool --create "KGB" "Konsole Governance Bundle" "haritos90" $< $@

# The banner is a 3D model of its parts.
$(OUT)/$(APP_ID).bnr: $(wildcard $(META)/banner/*.png) $(META)/banner.wav tools/banner.py tools/banner_art.py tools/banner_cgfx.py tools/banner_read.py Makefile
	@mkdir -p $(OUT)
	python3 -I -B tools/banner.py model $(META)/banner $(OUT)/banner.cgfx
	bannertool makebanner -ci $(OUT)/banner.cgfx -a $(META)/banner.wav -o $@
	python3 -I -B tools/banner.py check $@ $(OUT)/banner.cgfx

3dsx: elf $(OUT)/$(APP_ID).smdh
	3dsxtool $(ELF) $(OUT)/$(APP_ID).3dsx --smdh=$(OUT)/$(APP_ID).smdh

cia: elf $(OUT)/$(APP_ID).smdh $(OUT)/$(APP_ID).bnr
	makerom -f cia -o $(OUT)/$(APP_ID).cia -target t -exefslogo -rsf $(META)/app.rsf -DAPP_ID=$(APP_ID) \
		-elf $(ELF) -icon $(OUT)/$(APP_ID).smdh -banner $(OUT)/$(APP_ID).bnr
	RUSTFLAGS="$(strip $(RUSTFLAGS) -D warnings)" cargo run -q --locked --release -p server --example ciaver -- $(OUT)/$(APP_ID).cia $(TITLE_VERSION)

qr:
	@test "$$(printf '%s\n' "$$RELEASE_REPO" | wc -l | tr -d ' \t')" -eq 1 && \
		printf '%s\n' "$$RELEASE_REPO" | LC_ALL=C grep -Eq '^[A-Za-z0-9._-]+/[A-Za-z0-9._-]+$$' && \
		! printf '%s\n' "$$RELEASE_REPO" | LC_ALL=C grep -Eq '(^|/)\.(/|$$)|\.\.' || \
		{ echo "invalid RELEASE_REPO: expected name/repo" >&2; exit 1; }
	@mkdir -p $(OUT)
	RUSTFLAGS="$(strip $(RUSTFLAGS) -D warnings)" cargo run -q --locked --release -p ui --example release_qr -- \
		"https://github.com/$$RELEASE_REPO/releases/download/v$(VERSION)/$(APP_ID).cia" $(OUT)/$(APP_ID)-cia-qr.png
	RUSTFLAGS="$(strip $(RUSTFLAGS) -D warnings)" cargo run -q --locked --release -p ui --example release_qr -- \
		"https://github.com/$$RELEASE_REPO/releases/download/v$(VERSION)/$(APP_ID).3dsx" $(OUT)/$(APP_ID)-3dsx-qr.png

# The release from its clean tag, signed when KGB_SIGNING_KEY names the key.
dist:
	sh tools/release-tree.sh $(VERSION)
	$(MAKE) --no-print-directory package
	@if [ -n "$$KGB_SIGNING_KEY" ]; then $(MAKE) --no-print-directory sign; else \
		echo "warning: unsigned build, set KGB_SIGNING_KEY to sign $(OUT)/version.txt" >&2; fi

# version.txt goes with each GitHub release: version, tab, the package's SHA-256.
package: 3dsx cia qr
	cp LICENSE README.md $(OUT)/
	python3 -I -B tools/credits.py $(OUT)/THIRD-PARTY.md
	sh tools/build-info.sh $(VERSION) > $(OUT)/build-info.txt
	cd $(OUT) && chmod 644 $(ZIPPED) && $(if $(STAMP),TZ=UTC0 touch -t $(STAMP) $(ZIPPED) &&) \
		rm -f $(ZIP) && TZ=UTC0 zip -q -X -D $(ZIP) $(ZIPPED)
	cd $(OUT) && sum=$$({ sha256sum $(APP_ID).cia 2>/dev/null || shasum -a 256 $(APP_ID).cia; } | cut -d ' ' -f 1) && \
		printf '%s\t%s\n' "$(VERSION)" "$$sum" > version.txt
	rm -f $(OUT)/version.txt.sig
	$(MAKE) --no-print-directory verify-package

CHECK_PACKAGE = python3 -I -B tools/check_package.py --out $(OUT) --rsf $(META)/app.rsf \
	--version $(VERSION) --title-version $(TITLE_VERSION) --zip $(ZIP)

verify-package:
	python3 -I -B tools/check_stacks.py --elf $(ELF) --rsf $(META)/app.rsf --cia $(OUT)/$(APP_ID).cia
	python3 -I -B tools/check_binary.py --elf $(ELF) --rsf $(META)/app.rsf --version $(VERSION) \
		--cia $(OUT)/$(APP_ID).cia --3dsx $(OUT)/$(APP_ID).3dsx --zip $(OUT)/$(ZIP)
	$(CHECK_PACKAGE)

# Signs a packaged version.txt; the release job runs the same script.
sign:
	@test -n "$$KGB_SIGNING_KEY" || { echo "set KGB_SIGNING_KEY to sign $(OUT)/version.txt" >&2; exit 1; }
	sh tools/sign.sh $(OUT) "$$KGB_SIGNING_KEY"
	RUSTFLAGS="$(strip $(RUSTFLAGS) -D warnings)" cargo run -q --locked --release -p server --example verify -- $(OUT)/version.txt && \
		$(CHECK_PACKAGE) --require-sig || { rm -f $(OUT)/version.txt.sig; exit 1; }
	@echo "signed $(OUT)/version.txt"

# The console program's library runs its tests here too.
test:
	RUSTFLAGS="$(strip $(RUSTFLAGS) -D warnings)" RUSTDOCFLAGS="$(strip $(RUSTDOCFLAGS) -D warnings)" cargo test --locked --workspace

# Everything a change must pass; the hook and the workflows run these.
check: check-host check-app

# Formatting, host lints and every test; no console toolchain needed.
check-host: check-tools check-scripts
	cargo fmt --all --check
	cargo clippy --locked -p lang --all-features --all-targets -- -D warnings
	cargo clippy --locked -p server -p ui --all-targets -- -D warnings
	cargo clippy --locked -p app --lib --tests -- -D warnings
	RUSTFLAGS="$(strip $(RUSTFLAGS) -D warnings)" RUSTDOCFLAGS="$(strip $(RUSTDOCFLAGS) -D warnings)" cargo test --locked -q --workspace
	cargo test --locked -q -p p384 -p rar-codec -p sevenz-rust2 --lib
	python3 -I -B tools/credits.py --check

check-tools:
	python3 -I -B -m unittest discover -q -s tools -p 'test_*.py'

# Each page's scripts joined as the page runs them, then the tools.
check-scripts:
	@for page in $(WEB)/*.html; do \
		scripts=$$(sed -n 's|^ *{{part:\(.*\.js\)}}$$|$(WEB)/\1|p' "$$page"); \
		[ -n "$$scripts" ] || continue; \
		{ echo '"use strict";'; cat $$scripts; } | node --check - && \
		cat $$scripts | $(DENO) deno lint -q --no-config --compact $(DENO_RULES) - || \
		{ echo "$$page: lines count from the start of these, joined:" $$scripts >&2; exit 1; }; \
	done
	ruff check --no-cache --quiet tools

# Lints the console program; needs the console toolchain.
check-app:
	SOURCE_DATE_EPOCH=$(CHECK_EPOCH) cargo 3ds clippy --locked --release -p app -- -D warnings

# Runs the commit check and the gate before every push.
hooks:
	git config core.hooksPath tools/hooks

version:
	@echo $(VERSION)

clean:
	cargo clean
	rm -rf $(OUT)
