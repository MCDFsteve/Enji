#!/bin/sh
# Builds a self-contained, cross-distro Linux AppImage from the tarball
# produced by `bern package --target <linux|linux-qt|linux-md3e>`, and places
# it alongside the other release artifacts in `target/bern/dist/`.

set -eu

QUICK_SHARUN_REV="8372ea406476c6be097500fa8f45ec4dd25a629b"
QUICK_SHARUN_URL="https://raw.githubusercontent.com/pkgforge-dev/Anylinux-AppImages/${QUICK_SHARUN_REV}/useful-tools/quick-sharun.sh"
QUICK_SHARUN_SHA256="42a8f55991c144a30b627ffe7036c177f45268c04b2d143923d2751b05bc2ecd"

LINUX_UI="gtk"
while [ $# -gt 0 ]; do
	case "$1" in
		--ui)
			if [ $# -lt 2 ]; then
				printf '%s\n' "error: --ui requires an argument (gtk|qt|md3e)" >&2
				exit 1
			fi
			LINUX_UI="$2"
			shift 2
			;;
		--ui=*)
			LINUX_UI="${1#--ui=}"
			shift
			;;
		*)
			printf '%s\n' "error: unknown argument: $1" >&2
			exit 1
			;;
	esac
done

case "$LINUX_UI" in
	gtk)
		TARBALL_SUFFIX=""
		VARIANT_SLUG="linux-gtk-gnome"
		TARGET_NAME="linux"
		;;
	qt)
		TARBALL_SUFFIX="-qt"
		VARIANT_SLUG="linux-qt-kde"
		TARGET_NAME="linux-qt"
		;;
	md3e)
		TARBALL_SUFFIX=""
		VARIANT_SLUG="linux-md3e-niri"
		TARGET_NAME="linux-md3e"
		;;
	*)
		printf '%s\n' "error: unsupported Linux UI variant: $LINUX_UI (expected gtk, qt, or md3e)" >&2
		exit 1
		;;
esac

REPO_ROOT=$(CDPATH= cd -- "$(dirname -- "$0")/../.." && pwd)
cd "$REPO_ROOT"

VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' Bern.toml | head -n 1)
if [ -z "$VERSION" ]; then
	printf '%s\n' "error: failed to read version from Bern.toml" >&2
	exit 1
fi

BUNDLE_ID=$(sed -n 's/^bundle_id = "\(.*\)"/\1/p' Bern.toml | head -n 1)
if [ -z "$BUNDLE_ID" ]; then
	printf '%s\n' "error: failed to read bundle_id from Bern.toml" >&2
	exit 1
fi

HOST_ARCH=$(uname -m)
case "$HOST_ARCH" in
	x86_64)
		ARCH_SHORT="x64"
		APPIMAGE_ARCH="x86_64"
		;;
	aarch64|arm64)
		ARCH_SHORT="arm64"
		APPIMAGE_ARCH="aarch64"
		;;
	*)
		printf '%s\n' "error: unsupported Linux architecture: $HOST_ARCH" >&2
		exit 1
		;;
esac

DIST_DIR="${REPO_ROOT}/target/bern/dist"
TARBALL="${DIST_DIR}/Enji-${VERSION}-linux-${ARCH_SHORT}${TARBALL_SUFFIX}.tar.gz"
OUTNAME="Enji-${VERSION}-${VARIANT_SLUG}-${ARCH_SHORT}.AppImage"

if [ ! -f "$TARBALL" ]; then
	printf '%s\n' "error: expected tarball not found: $TARBALL" >&2
	printf '%s\n' "run 'bern package --target ${TARGET_NAME}' before this script." >&2
	exit 1
fi

BASE_TMP="${RUNNER_TEMP:-${TMPDIR:-/tmp}}"
WORK_DIR=$(mktemp -d "${BASE_TMP%/}/enji-appimage.XXXXXX")
cleanup() {
	rm -rf "$WORK_DIR"
}
trap cleanup EXIT INT TERM

EXTRACT_DIR="${WORK_DIR}/extract"
APPDIR="${WORK_DIR}/AppDir"
OUT_DIR="${WORK_DIR}/out"
SHARUN_TMP="${WORK_DIR}/tmp"
QUICK_SHARUN="${WORK_DIR}/quick-sharun.sh"

mkdir -p "$EXTRACT_DIR" "$APPDIR/bin" "$APPDIR/share/icons/hicolor" "$OUT_DIR" "$SHARUN_TMP"

tar -xzf "$TARBALL" -C "$EXTRACT_DIR"

SRC_DIR="${EXTRACT_DIR}/Enji"
if [ ! -x "${SRC_DIR}/enji" ]; then
	printf '%s\n' "error: extracted tarball is missing Enji/enji" >&2
	exit 1
fi

# sharun executes Enji with /proc/self/exe pointing at AppDir/bin/enji, so
# placing resources/, icons/ and skills/ beside it keeps Bern's relative
# lookups working unchanged across GTK, Qt and GPUI backends. The companion
# CLI (Enji/bin/enji) shares the executable name and is intentionally omitted
# from the GUI AppImage.
cp -p "${SRC_DIR}/enji" "${APPDIR}/bin/enji"
chmod 755 "${APPDIR}/bin/enji"

if [ -d "${SRC_DIR}/resources" ]; then
	cp -a "${SRC_DIR}/resources" "${APPDIR}/bin/resources"
fi
if [ -d "${SRC_DIR}/icons" ]; then
	cp -a "${SRC_DIR}/icons" "${APPDIR}/bin/icons"
fi
if [ -d "${SRC_DIR}/skills" ]; then
	cp -a "${SRC_DIR}/skills" "${APPDIR}/bin/skills"
fi

if [ -d "${SRC_DIR}/icons/hicolor" ]; then
	cp -a "${SRC_DIR}/icons/hicolor/." "${APPDIR}/share/icons/hicolor/"
elif [ -d "${REPO_ROOT}/assets/icon/hicolor" ]; then
	# GPUI packages do not emit icons/hicolor/, so populate the AppDir icon
	# theme directly from the repository assets under the bundle ID name.
	for src_icon in "${REPO_ROOT}"/assets/icon/hicolor/*/apps/enji.*; do
		[ -f "$src_icon" ] || continue
		rel_dir=${src_icon#"${REPO_ROOT}/assets/icon/hicolor/"}
		rel_dir=${rel_dir%/enji.*}
		ext=${src_icon##*.}
		mkdir -p "${APPDIR}/share/icons/hicolor/${rel_dir}"
		cp -p "$src_icon" "${APPDIR}/share/icons/hicolor/${rel_dir}/${BUNDLE_ID}.${ext}"
	done
fi

TOP_ICON=""
for candidate in \
	"${SRC_DIR}/icons/hicolor/256x256/apps/${BUNDLE_ID}.png" \
	"${SRC_DIR}/icons/${BUNDLE_ID}.png" \
	"${REPO_ROOT}/assets/icon/hicolor/256x256/apps/enji.png" \
	"${SRC_DIR}/resources/icons/app.png"; do
	if [ -f "$candidate" ]; then
		TOP_ICON="$candidate"
		break
	fi
done
if [ -z "$TOP_ICON" ]; then
	printf '%s\n' "error: application icon not found for ${LINUX_UI} build" >&2
	exit 1
fi
cp -p "$TOP_ICON" "${APPDIR}/${BUNDLE_ID}.png"
cp -p "$TOP_ICON" "${APPDIR}/.DirIcon"

cat <<EOF > "${APPDIR}/${BUNDLE_ID}.desktop"
[Desktop Entry]
Type=Application
Name=Enji Music
Name[zh_CN]=Enji Music
Name[en]=Enji Music
Exec=enji
Icon=${BUNDLE_ID}
Terminal=false
Categories=AudioVideo;Audio;Music;Player;
StartupNotify=true
StartupWMClass=${BUNDLE_ID}
DBusActivatable=false
EOF

# WebKitGTK and QtWebEngine sandbox web processes using unprivileged userns.
# On hosts that restrict unprivileged user namespaces without a per-path
# AppArmor profile (such as Ubuntu 24.04+ for portable AppImages), the
# sandbox fails and aborts the app when opening a WebPage or JS plugin. Keep
# sandboxing enabled wherever userns works, and fall back only when blocked.
cat <<'EOF' > "${APPDIR}/bin/20-web-sandbox.hook"
#!/bin/sh
if command -v unshare >/dev/null 2>&1; then
	if ! unshare -Urm true >/dev/null 2>&1; then
		if [ -z "${WEBKIT_DISABLE_SANDBOX_THIS_IS_DANGEROUS+x}" ]; then
			export WEBKIT_DISABLE_SANDBOX_THIS_IS_DANGEROUS=1
		fi
		if [ -z "${QTWEBENGINE_DISABLE_SANDBOX+x}" ]; then
			export QTWEBENGINE_DISABLE_SANDBOX=1
		fi
	fi
fi
EOF
chmod 644 "${APPDIR}/bin/20-web-sandbox.hook"

curl --proto '=https' --tlsv1.2 -fsSL "$QUICK_SHARUN_URL" -o "$QUICK_SHARUN"
ACTUAL_SHA256=$(sha256sum "$QUICK_SHARUN" | awk '{print $1}')
if [ "$ACTUAL_SHA256" != "$QUICK_SHARUN_SHA256" ]; then
	printf '%s\n' "error: quick-sharun.sh SHA-256 mismatch" >&2
	printf '%s\n' "  expected: $QUICK_SHARUN_SHA256" >&2
	printf '%s\n' "  actual:   $ACTUAL_SHA256" >&2
	exit 1
fi
chmod +x "$QUICK_SHARUN"

(
	cd "$WORK_DIR"
	TMPDIR="$SHARUN_TMP" \
	APPDIR="$APPDIR" \
	APPIMAGE_ARCH="$APPIMAGE_ARCH" \
	USE_HOST_DRIVERS=1 \
	DEPLOY_PULSE=1 \
	MAIN_BIN=enji \
	"$QUICK_SHARUN" "${APPDIR}/bin/enji"
)

(
	cd "$WORK_DIR"
	env -u GITHUB_REPOSITORY -u UPINFO \
		TMPDIR="$SHARUN_TMP" \
		APPDIR="$APPDIR" \
		APPIMAGE_ARCH="$APPIMAGE_ARCH" \
		OUTPATH="$OUT_DIR" \
		OUTNAME="$OUTNAME" \
		VERSION="$VERSION" \
		"$QUICK_SHARUN" --make-appimage
)

BUILT_APPIMAGE="${OUT_DIR}/${OUTNAME}"
if [ ! -f "$BUILT_APPIMAGE" ]; then
	printf '%s\n' "error: expected AppImage not created: $BUILT_APPIMAGE" >&2
	exit 1
fi

# GPUI (md3e) requires an EGL/Vulkan/Wayland compositor and panics under
# headless Xvfb, so skip the Xvfb smoke test for md3e builds.
if [ "${SKIP_APPIMAGE_TEST:-0}" != "1" ] && [ "$LINUX_UI" != "md3e" ] && command -v xvfb-run >/dev/null 2>&1; then
	(
		cd "$WORK_DIR"
		TMPDIR="$SHARUN_TMP" \
		APPIMAGE_ARCH="$APPIMAGE_ARCH" \
		"$QUICK_SHARUN" --test "$BUILT_APPIMAGE"
	)
fi

cp -p "$BUILT_APPIMAGE" "${DIST_DIR}/${OUTNAME}"
chmod 755 "${DIST_DIR}/${OUTNAME}"
printf '%s\n' "Created ${DIST_DIR}/${OUTNAME}"
