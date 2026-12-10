use std::path::{Path, PathBuf};
use std::{env, fs};

/// Ports that install a static library only for the build itself, not for linking.
const HOST_TOOLS: &[&str] = &["pkgconf"];

fn main() {
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("cargo sets OUT_DIR"));
    fs::write(out.join("third_party_licenses.txt"), licenses())
        .expect("writing the licence notices into OUT_DIR");
}

/// The copyright notice of every vcpkg port the binary links statically.
fn licenses() -> String {
    let triplet_dir = vcpkg_triplet_dir();
    let triplet = triplet_dir
        .file_name()
        .and_then(|name| name.to_str())
        .expect("the vcpkg triplet folder has a UTF-8 name");
    let info = triplet_dir.with_file_name("vcpkg").join("info");
    println!("cargo::rerun-if-changed={}", info.display());

    let entries = fs::read_dir(&info).unwrap_or_else(|error| {
        panic!(
            "can't read {}, so the vcpkg libraries aren't installed as crates/native/README.md \
             describes: {error}",
            info.display()
        )
    });
    let mut ports = Vec::new();
    for entry in entries {
        let path = entry.expect("listing vcpkg's info folder").path();
        let Some(stem) = path.file_stem().and_then(|stem| stem.to_str()) else {
            continue;
        };
        let mut fields = stem.rsplitn(3, '_');
        let (Some(port_triplet), Some(version), Some(port)) =
            (fields.next(), fields.next(), fields.next())
        else {
            continue;
        };
        if port_triplet != triplet || HOST_TOOLS.contains(&port) {
            continue;
        }
        let files = fs::read_to_string(&path).expect("reading a vcpkg file list");
        let static_library = files.lines().any(|file| {
            Path::new(file)
                .extension()
                .is_some_and(|extension| extension == "a" || extension == "lib")
        });
        if static_library {
            ports.push((port.to_owned(), version.to_owned()));
        }
    }
    ports.sort();

    let mut text = String::new();
    for (port, version) in &ports {
        let copyright = triplet_dir.join("share").join(port).join("copyright");
        let notice = fs::read_to_string(&copyright)
            .unwrap_or_else(|error| panic!("reading {}: {error}", copyright.display()));
        section(
            &mut text,
            &format!("{port} {version}, a vcpkg port"),
            &notice,
        );
    }
    text
}

/// `<installed>/<triplet>`: from the `PKG_CONFIG_LIBDIR` the pkg-config crate uses for this target
/// (`<installed>/<triplet>/lib/pkgconfig`), else from `VCPKG_ROOT` and `VCPKGRS_TRIPLET`, where
/// `ffmpeg-sys-next` finds the libraries.
fn vcpkg_triplet_dir() -> PathBuf {
    let target = env::var("TARGET").expect("cargo sets TARGET");
    let host = env::var("HOST").expect("cargo sets HOST");
    let kind = if target == host { "HOST" } else { "TARGET" };
    // The pkg-config crate reads the first of these that is set.
    let pkgconfig_variables = [
        format!("PKG_CONFIG_LIBDIR_{target}"),
        format!("PKG_CONFIG_LIBDIR_{}", target.replace('-', "_")),
        format!("{kind}_PKG_CONFIG_LIBDIR"),
        "PKG_CONFIG_LIBDIR".to_owned(),
    ];
    let vcpkg_variables = ["VCPKG_ROOT", "VCPKGRS_TRIPLET"];
    for variable in pkgconfig_variables
        .iter()
        .map(String::as_str)
        .chain(vcpkg_variables)
    {
        println!("cargo::rerun-if-env-changed={variable}");
    }
    let from_pkgconfig = pkgconfig_variables
        .iter()
        .find_map(env::var_os)
        .and_then(|pkgconfig| {
            Path::new(&pkgconfig)
                .parent()
                .and_then(Path::parent)
                .map(Path::to_owned)
        });
    if let Some(triplet_dir) = from_pkgconfig {
        return triplet_dir;
    }
    let (Some(root), Some(triplet)) = (env::var_os("VCPKG_ROOT"), env::var_os("VCPKGRS_TRIPLET"))
    else {
        panic!(
            "set PKG_CONFIG_LIBDIR, or VCPKG_ROOT and VCPKGRS_TRIPLET, as crates/native/README.md \
             describes"
        );
    };
    PathBuf::from(root).join("installed").join(triplet)
}

fn section(text: &mut String, title: &str, notice: &str) {
    text.push_str("==== ");
    text.push_str(title);
    text.push_str(" ====\n\n");
    text.push_str(notice.trim_end());
    text.push_str("\n\n");
}
