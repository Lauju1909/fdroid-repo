use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::env;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;
use walkdir::WalkDir;

const GITHUB_USER_DEFAULT: &str = "Lauju1909";
const REPO_NAME_DEFAULT: &str = "fdroid-repo";
const REPO_FINGERPRINT: &str = "6CB811B89526A24CE7D41FB3FB4045B9FD0541D2017F96127CA4C407D43FCF0F";

#[derive(Debug, Clone, Serialize, Deserialize)]
struct AppEntry {
    #[serde(default)]
    id: Option<String>,
    repo: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    author: Option<String>,
    #[serde(default)]
    category: String,
    #[serde(default)]
    summary: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    desc: Option<String>,
    #[serde(default)]
    package_name: Option<String>,
    #[serde(default)]
    version_name: Option<String>,
    #[serde(default)]
    version_code: Option<u64>,
    #[serde(default)]
    release_tag: Option<String>,
    #[serde(default)]
    direct_apk_url: Option<String>,
    #[serde(default)]
    release_date: Option<String>,
    #[serde(default)]
    icon: Option<String>,
    #[serde(default)]
    icon_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    status: Option<String>,
    #[serde(
        default,
        rename = "paymentType",
        alias = "payment_type",
        skip_serializing_if = "Option::is_none"
    )]
    payment_type: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    price: Option<String>,
    #[serde(
        default,
        rename = "paymentUrl",
        alias = "payment_url",
        skip_serializing_if = "Option::is_none"
    )]
    payment_url: Option<String>,
    #[serde(
        default,
        rename = "isBeta",
        alias = "is_beta",
        skip_serializing_if = "Option::is_none"
    )]
    is_beta: Option<bool>,
    #[serde(
        default,
        rename = "hideAuthor",
        alias = "hide_author",
        skip_serializing_if = "Option::is_none"
    )]
    hide_author: Option<bool>,
    #[serde(flatten)]
    extra: HashMap<String, serde_json::Value>,
}

#[derive(Debug, Clone, Deserialize)]
struct GitHubAsset {
    #[serde(default)]
    url: String,
    name: String,
    browser_download_url: String,
}

#[derive(Debug, Deserialize)]
struct GitHubRelease {
    #[serde(default)]
    tag_name: String,
    #[serde(default)]
    published_at: String,
    #[serde(default)]
    assets: Vec<GitHubAsset>,
}

fn patch_axml_content(content: &str) -> String {
    content
        .lines()
        .map(|line| {
            if line.contains("pass # raise ResParserError") {
                line.to_string()
            } else {
                line.replace("raise ResParserError", "pass # raise ResParserError")
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn patch_apk_content(content: &str) -> String {
    content
        .lines()
        .map(|line| {
            if line.contains("pass # raise APKError") {
                line.to_string()
            } else {
                line.replace("raise APKError", "pass # raise APKError")
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn patch_update_py_content(content: &str) -> (String, bool) {
    if content.contains("logging.warning(f'scan_apk failed on {apkfile}: {e}')") {
        return (content.to_string(), false);
    }
    let mut new_lines = Vec::new();
    let mut patched = false;
    for line in content.lines() {
        if line.trim() == "apk = scan_apk(apkfile)" {
            let indent = line
                .chars()
                .take_while(|c| c.is_whitespace())
                .collect::<String>();
            new_lines.push(format!("{}try:", indent));
            new_lines.push(format!("{}    apk = scan_apk(apkfile)", indent));
            new_lines.push(format!("{}except Exception as e:", indent));
            new_lines.push(format!(
                "{}    logging.warning(f'scan_apk failed on {{apkfile}}: {{e}}')",
                indent
            ));
            new_lines.push(format!("{}    return None", indent));
            patched = true;
        } else {
            new_lines.push(line.to_string());
        }
    }
    (new_lines.join("\n"), patched)
}

fn patch_androguard_and_fdroid() {
    println!("=== [Rust] Patching Androguard & fdroidserver for Modern Android Compatibility ===");
    let roots = ["/usr/lib/python3", "/usr/local/lib"];
    let mut axml_files = Vec::new();
    let mut apk_files = Vec::new();
    let mut update_files = Vec::new();

    for root in &roots {
        if !Path::new(root).exists() {
            continue;
        }
        for entry in WalkDir::new(root).into_iter().filter_map(Result::ok) {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            if let Some(name) = path.file_name().and_then(|s| s.to_str()) {
                match name {
                    "axml.py" => axml_files.push(path.to_path_buf()),
                    "apk.py" => apk_files.push(path.to_path_buf()),
                    "update.py" if path.to_string_lossy().contains("fdroidserver") => {
                        update_files.push(path.to_path_buf());
                    }
                    _ => {}
                }
            }
        }
    }

    for f in axml_files {
        if let Ok(content) = fs::read_to_string(&f) {
            println!("Patching axml {:?}...", f);
            let patched = patch_axml_content(&content);
            let _ = fs::write(&f, patched);
        }
    }

    for f in apk_files {
        if let Ok(content) = fs::read_to_string(&f) {
            println!("Patching apk {:?}...", f);
            let patched = patch_apk_content(&content);
            let _ = fs::write(&f, patched);
        }
    }

    for f in update_files {
        if let Ok(content) = fs::read_to_string(&f) {
            println!("Checking / patching scan_apk in {:?}...", f);
            let (updated, patched) = patch_update_py_content(&content);
            if patched {
                println!("Successfully patched {:?} with consistent indentation.", f);
                let _ = fs::write(&f, updated);
            }
        }
    }
}

fn http_agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout_read(Duration::from_secs(60))
        .timeout_write(Duration::from_secs(30))
        .user_agent("FDroid-Rust-Builder/2.0 (compatible; Android-Accessibility-Catalog)")
        .build()
}

fn fetch_releases(repo_full_name: &str) -> Vec<GitHubRelease> {
    let url = format!(
        "https://api.github.com/repos/{}/releases?per_page=5",
        repo_full_name
    );
    let agent = http_agent();
    let mut req = agent
        .get(&url)
        .set("Accept", "application/vnd.github.v3+json");
    if let Ok(token) = env::var("GITHUB_TOKEN") {
        if !token.trim().is_empty() {
            req = req.set("Authorization", &format!("token {}", token.trim()));
        }
    }

    match req.call() {
        Ok(resp) => resp.into_json::<Vec<GitHubRelease>>().unwrap_or_default(),
        Err(e) => {
            eprintln!("Error fetching releases for {}: {}", repo_full_name, e);
            Vec::new()
        }
    }
}

fn download_file(api_url: &str, browser_url: &str, dest_path: &Path) -> bool {
    println!("Downloading to {:?}...", dest_path);
    if let Some(parent) = dest_path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let token = env::var("GITHUB_TOKEN").unwrap_or_default();
    let dest_str = dest_path.to_string_lossy();

    // 1. Try via GitHub API with curl (fast, reliable, bypasses S3 redirect gateway issues)
    if !api_url.is_empty() {
        let mut cmd = Command::new("curl");
        cmd.args(["-fSL", "--retry", "3", "-H", "Accept: application/octet-stream"]);
        if !token.trim().is_empty() {
            cmd.args(["-H", &format!("Authorization: token {}", token.trim())]);
        }
        cmd.args(["-o", &dest_str, api_url]);
        if let Ok(status) = cmd.status() {
            if status.success()
                && dest_path.exists()
                && fs::metadata(dest_path)
                    .map(|m| m.len() > 1000)
                    .unwrap_or(false)
            {
                println!(
                    "Saved {:?} via GitHub API ({} bytes)",
                    dest_path,
                    fs::metadata(dest_path).map(|m| m.len()).unwrap_or(0)
                );
                return true;
            }
        }
        let _ = fs::remove_file(dest_path);
    }

    // 2. Try via browser_download_url with curl
    if !browser_url.is_empty() {
        let mut cmd = Command::new("curl");
        cmd.args(["-fSL", "--retry", "3", "-o", &dest_str, browser_url]);
        if let Ok(status) = cmd.status() {
            if status.success()
                && dest_path.exists()
                && fs::metadata(dest_path)
                    .map(|m| m.len() > 1000)
                    .unwrap_or(false)
            {
                println!(
                    "Saved {:?} via browser download URL ({} bytes)",
                    dest_path,
                    fs::metadata(dest_path).map(|m| m.len()).unwrap_or(0)
                );
                return true;
            }
        }
        let _ = fs::remove_file(dest_path);
    }

    // 3. Fallback via ureq
    let target_url = if !browser_url.is_empty() {
        browser_url
    } else {
        api_url
    };
    if target_url.is_empty() {
        return false;
    }
    let agent = http_agent();
    for attempt in 1..=3 {
        let mut req = agent.get(target_url).set(
            "Accept",
            "application/vnd.android.package-archive, application/octet-stream, */*",
        );
        if target_url.contains("api.github.com") && !token.trim().is_empty() {
            req = req.set("Authorization", &format!("token {}", token.trim()));
        }
        match req.call() {
            Ok(resp) => {
                let mut bytes = Vec::new();
                if resp.into_reader().read_to_end(&mut bytes).is_ok()
                    && bytes.len() > 1000
                    && fs::write(dest_path, &bytes).is_ok()
                {
                    println!("Saved {:?} via ureq ({} bytes)", dest_path, bytes.len());
                    return true;
                }
            }
            Err(e) => {
                eprintln!(
                    "Download attempt {}/3 failed for {}: {}",
                    attempt, target_url, e
                );
                std::thread::sleep(Duration::from_secs(2));
            }
        }
    }
    let _ = fs::remove_file(dest_path);
    false
}

fn fetch_app_icon(
    repo_full_name: &str,
    configured_icon: Option<&str>,
    dest_dir: &Path,
    safe_repo_prefix: &str,
) -> Option<String> {
    let icon_filename = format!("{}.png", safe_repo_prefix);
    let icon_dest = dest_dir.join(&icon_filename);
    if icon_dest.exists() && fs::metadata(&icon_dest).map(|m| m.len() > 100).unwrap_or(false) {
        return Some(format!("icons/{}", icon_filename));
    }

    let agent = http_agent();
    let save_icon = |data: &[u8]| -> Option<String> {
        if data.len() <= 100 {
            return None;
        }
        let _ = fs::create_dir_all(dest_dir);
        if fs::write(&icon_dest, data).is_ok() {
            return Some(format!("icons/{}", icon_filename));
        }
        None
    };

    // Fast path: use icon URL explicitly configured in apps.json (1 HTTP request instead of up to 18)
    if let Some(url) = configured_icon {
        let trimmed = url.trim();
        if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
            if let Ok(resp) = agent.get(trimmed).call() {
                if resp.status() == 200 {
                    let mut data = Vec::new();
                    if resp.into_reader().read_to_end(&mut data).is_ok() {
                        if let Some(rel) = save_icon(&data) {
                            return Some(rel);
                        }
                    }
                }
            }
        }
    }

    let candidates = [
        "fastlane/metadata/android/de-DE/images/icon.png",
        "android/app/src/main/res/mipmap-xxxhdpi/ic_launcher.png",
        "app/src/main/res/mipmap-xxxhdpi/ic_launcher.png",
        "www/icon-512.png",
        "icon.png",
    ];
    for rel_path in &candidates {
        let raw_url = format!(
            "https://raw.githubusercontent.com/{}/main/{}",
            repo_full_name, rel_path
        );
        if let Ok(resp) = agent.get(&raw_url).call() {
            if resp.status() == 200 {
                let mut data = Vec::new();
                if resp.into_reader().read_to_end(&mut data).is_ok() {
                    if let Some(rel) = save_icon(&data) {
                        return Some(rel);
                    }
                }
            }
        }
    }
    None
}

fn create_fallback_icon(icon_path: &Path) {
    if icon_path.exists() {
        return;
    }
    let png_b64 = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";
    if let Ok(bytes) = BASE64.decode(png_b64) {
        if let Some(parent) = icon_path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let _ = fs::write(icon_path, bytes);
    }
}

fn resign_apk_if_needed(
    apk_path: &Path,
    keystore_path: &Path,
    keystore_pass: &str,
    key_alias: &str,
) -> bool {
    if !keystore_path.exists() {
        return false;
    }
    println!(
        "Signing {:?} with official release key ({})...",
        apk_path.file_name().unwrap_or_default(),
        key_alias
    );
    let pass_arg = format!("pass:{}", keystore_pass);
    let status = Command::new("apksigner")
        .args([
            "sign",
            "--ks",
            &keystore_path.to_string_lossy(),
            "--ks-key-alias",
            key_alias,
            "--ks-pass",
            &pass_arg,
            "--key-pass",
            &pass_arg,
            "--v1-signing-enabled",
            "true",
            "--v2-signing-enabled",
            "true",
            "--v3-signing-enabled",
            "true",
            &apk_path.to_string_lossy(),
        ])
        .status();

    match status {
        Ok(s) if s.success() => true,
        _ => {
            eprintln!("Warning: apksigner failed on {:?}", apk_path);
            false
        }
    }
}

fn extract_index_json_from_jar(jar_path: &Path, output_json_path: &Path) -> bool {
    if !jar_path.exists() {
        return false;
    }
    if let Ok(file) = fs::File::open(jar_path) {
        if let Ok(mut archive) = zip::ZipArchive::new(file) {
            if let Ok(mut index_file) = archive.by_name("index-v1.json") {
                let mut content = Vec::new();
                if index_file.read_to_end(&mut content).is_ok() {
                    if let Some(parent) = output_json_path.parent() {
                        let _ = fs::create_dir_all(parent);
                    }
                    if fs::write(output_json_path, &content).is_ok() {
                        println!("Extracted index-v1.json successfully from {:?} ({} bytes)", jar_path, content.len());
                        return true;
                    }
                }
            }
        }
    }
    false
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> std::io::Result<()> {
    if !dst.exists() {
        fs::create_dir_all(dst)?;
    }
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let file_type = entry.file_type()?;
        let src_path = entry.path();
        let dst_path = dst.join(entry.file_name());
        if file_type.is_dir() {
            copy_dir_recursive(&src_path, &dst_path)?;
        } else {
            fs::copy(&src_path, &dst_path)?;
        }
    }
    Ok(())
}

fn html_escape(input: &str) -> String {
    input
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#x27;")
}

fn build_fdroid_deeplink(repo_url: &str) -> String {
    let without_scheme = repo_url
        .strip_prefix("https://")
        .or_else(|| repo_url.strip_prefix("http://"))
        .unwrap_or(repo_url);
    format!("fdroidrepos://{}", without_scheme)
}

fn decode_base64_secret(input: &str) -> Result<Vec<u8>, base64::DecodeError> {
    let cleaned: String = input.chars().filter(|c| !c.is_whitespace()).collect();
    BASE64.decode(cleaned)
}

fn select_best_apk_asset<'a>(assets: &'a [GitHubAsset]) -> Option<&'a GitHubAsset> {
    let mut release_apks: Vec<&'a GitHubAsset> = assets
        .iter()
        .filter(|a| {
            let lower = a.name.to_lowercase();
            lower.ends_with(".apk") && !lower.contains("debug") && !lower.contains("unsigned")
        })
        .collect();

    if release_apks.is_empty() {
        return None;
    }

    release_apks.sort_by_key(|a| {
        let lower = a.name.to_lowercase();
        if lower.starts_with("lauju_") || lower.contains("release") {
            0
        } else {
            1
        }
    });

    Some(release_apks[0])
}

fn generate_landing_page(apps_data: &[AppEntry], repo_url: &str, base_dir: &Path) {
    let mut app_cards_html = String::new();
    for app in apps_data {
        let name = html_escape(if app.name.is_empty() {
            &app.repo
        } else {
            &app.name
        });
        let summary = html_escape(if !app.summary.is_empty() {
            &app.summary
        } else if let Some(ref d) = app.desc {
            d
        } else {
            &app.description
        });
        let category = html_escape(if app.category.is_empty() {
            "Allgemein"
        } else {
            &app.category
        });
        let version = html_escape(app.release_tag.as_deref().unwrap_or("Aktuell"));
        let apk_url = app.direct_apk_url.as_deref().unwrap_or("#");
        let gh_url = html_escape(&format!("https://github.com/{}", app.repo));

        let dl_btn = if apk_url != "#" {
            let escaped_apk_url = html_escape(apk_url);
            format!(
                r#"<a href="{}" class="btn btn-primary" aria-label="{} Version {} direkt als APK herunterladen">📥 Direkt-APK ({})</a>"#,
                escaped_apk_url, name, version, version
            )
        } else {
            r#"<span class="badge">Noch kein APK-Release</span>"#.to_string()
        };

        app_cards_html.push_str(&format!(
            r#"
        <article class="app-card" role="listitem">
            <div class="app-header">
                <span class="category-badge">{category}</span>
                <h3>{name}</h3>
            </div>
            <p>{summary}</p>
            <div class="app-actions">
                {dl_btn}
                <a href="{gh_url}" target="_blank" rel="noopener" class="btn btn-secondary" aria-label="Quellcode von {name} auf GitHub ansehen">💻 GitHub</a>
            </div>
        </article>
        "#
        ));
    }

    let one_click_url = html_escape(&format!(
        "{}?fingerprint={}",
        build_fdroid_deeplink(repo_url),
        REPO_FINGERPRINT
    ));
    let full_copy_url = html_escape(&format!("{}?fingerprint={}", repo_url, REPO_FINGERPRINT));
    let repo_url = html_escape(repo_url);

    let html = format!(
        r#"<!DOCTYPE html>
<html lang="de">
<head>
    <meta charset="UTF-8">
    <meta name="viewport" content="width=device-width, initial-scale=1.0">
    <title>Barrierefreier F-Droid &amp; Neo Store App-Katalog</title>
    <style>
        :root {{
            --bg: #0f172a;
            --card: #1e293b;
            --text: #f8fafc;
            --muted: #cbd5e1;
            --accent: #38bdf8;
            --accent-dark: #0284c7;
            --success: #4ade80;
            --border: #334155;
            --focus: #facc15;
        }}
        * {{ box-sizing: border-box; }}
        body {{
            font-family: system-ui, -apple-system, sans-serif;
            background: var(--bg);
            color: var(--text);
            line-height: 1.6;
            margin: 0;
            padding: 0;
        }}
        header, main, footer {{
            max-width: 960px;
            margin: 0 auto;
            padding: 1.5rem;
        }}
        header {{
            border-bottom: 2px solid var(--border);
            margin-bottom: 1.5rem;
        }}
        h1 {{ font-size: 2rem; margin-bottom: 0.5rem; }}
        .repo-box {{
            background: var(--card);
            border: 2px solid var(--accent);
            border-radius: 12px;
            padding: 1.5rem;
            margin-bottom: 1.75rem;
        }}
        .step-box {{
            background: var(--card);
            border: 2px solid var(--border);
            border-radius: 12px;
            padding: 1.5rem;
            margin-bottom: 1.75rem;
        }}
        .repo-url {{
            display: block;
            width: 100%;
            background: #020617;
            color: var(--accent);
            border: 1px solid var(--border);
            padding: 0.85rem;
            font-size: 1rem;
            font-family: monospace;
            border-radius: 8px;
            margin: 0.75rem 0;
            word-break: break-all;
        }}
        .btn {{
            display: inline-block;
            padding: 0.85rem 1.35rem;
            border-radius: 8px;
            font-weight: 700;
            text-decoration: none;
            cursor: pointer;
            border: 2px solid transparent;
            font-size: 1.05rem;
            margin-right: 0.6rem;
            margin-top: 0.6rem;
        }}
        .btn:focus-visible, a:focus-visible, button:focus-visible {{
            outline: 3px solid var(--focus);
            outline-offset: 2px;
        }}
        .btn-primary {{
            background: var(--accent);
            color: #020617;
        }}
        .btn-primary:hover {{
            background: #7dd3fc;
        }}
        .btn-success {{
            background: var(--success);
            color: #020617;
        }}
        .btn-success:hover {{
            background: #86efac;
        }}
        .btn-secondary {{
            background: transparent;
            color: var(--text);
            border-color: var(--border);
        }}
        .copy-status {{
            margin-top: 0.75rem;
            color: var(--success);
            font-weight: 600;
            min-height: 1.5rem;
        }}
        .hint {{
            color: var(--muted);
            font-size: 0.95rem;
        }}
        .guide-list {{
            padding-left: 1.4rem;
            margin: 0.75rem 0 0 0;
        }}
        .guide-list li {{
            margin-bottom: 0.85rem;
        }}
        .app-grid {{
            display: grid;
            grid-template-columns: repeat(auto-fill, minmax(290px, 1fr));
            gap: 1.25rem;
        }}
        .app-card {{
            background: var(--card);
            border: 1px solid var(--border);
            border-radius: 12px;
            padding: 1.25rem;
            display: flex;
            flex-direction: column;
            justify-content: space-between;
        }}
        .category-badge {{
            display: inline-block;
            background: #334155;
            color: var(--accent);
            padding: 0.2rem 0.6rem;
            border-radius: 999px;
            font-size: 0.85rem;
            font-weight: 600;
            margin-bottom: 0.5rem;
        }}
        footer {{
            border-top: 1px solid var(--border);
            margin-top: 3rem;
            color: var(--muted);
            font-size: 0.9rem;
        }}
    </style>
</head>
<body>
    <header role="banner">
        <h1>♿ Barrierefreies F-Droid &amp; Neo Store Repository</h1>
        <p>Offizieller Katalog für barrierefreie Android-Apps (TalkBack-optimiert). Installiere zuerst <strong>Neo Store</strong> (oder <strong>F-Droid</strong>) und füge dann unten mit nur <strong>einem Klick</strong> diese Paketquelle hinzu.</p>
    </header>

    <main role="main">
        <section class="step-box" aria-labelledby="store-download-heading">
            <h2 id="store-download-heading">1️⃣ F-Droid oder Neo Store herunterladen (einmalig)</h2>
            <p>Um meine Apps bequem zu installieren und automatisch Updates zu erhalten, brauchst du <strong>F-Droid</strong> oder <strong>Neo Store</strong>. Beide sind kostenlose Open-Source-App-Stores und werden deshalb nicht im Google Play Store angeboten – hier bekommst du die sicheren Original-Downloads:</p>
            <div>
                <a class="btn btn-primary" href="https://f-droid.org/F-Droid.apk" aria-label="F-Droid direkt als offizielle APK herunterladen">
                    📥 F-Droid direkt herunterladen (APK)
                </a>
                <a class="btn btn-secondary" href="https://f-droid.org/de/" target="_blank" rel="noopener" aria-label="Offizielle deutsche F-Droid Webseite öffnen">
                    🌐 F-Droid Webseite
                </a>
                <a class="btn btn-secondary" href="https://github.com/NeoApplications/Neo-Store/releases/latest" target="_blank" rel="noopener" aria-label="Neo Store direkt als offizielle APK auf GitHub herunterladen">
                    📥 Neo Store herunterladen (GitHub APK)
                </a>
            </div>
        </section>

        <section class="repo-box" aria-labelledby="repo-heading">
            <h2 id="repo-heading">2️⃣ Mit 1 Klick in F-Droid oder Neo Store hinzufügen</h2>
            <p>Sobald <strong>F-Droid</strong> oder <strong>Neo Store</strong> installiert ist, tippe einfach auf dem Smartphone auf diesen Knopf – meine Paketquelle wird inklusive Sicherheits-Fingerprint sofort eingetragen:</p>
            <div>
                <a class="btn btn-success" href="{one_click_url}" aria-label="Paketquelle mit einem Klick direkt in F-Droid oder Neo Store eintragen">
                    ⚡ Mit 1 Klick in F-Droid / Neo Store hinzufügen
                </a>
                <button class="btn btn-secondary" type="button" onclick="copyRepoUrl()" aria-label="Paketquellen-Adresse inklusive Fingerprint in die Zwischenablage kopieren">
                    📋 URL kopieren (für manuelles Einfügen)
                </button>
            </div>
            <p class="copy-status" id="copyStatus" role="status" aria-live="polite"></p>
            <p class="hint">Adresse für manuelles Einfügen (<em>Einstellungen → Paketquellen → +</em>):</p>
            <code class="repo-url" id="repoUrlText">{repo_url}</code>
            <p class="hint">Sicherheits-Fingerprint (wird beim 1-Klick-Link automatisch übernommen): <code>{fingerprint}</code></p>
        </section>

        <section class="step-box" aria-labelledby="guide-heading">
            <h2 id="guide-heading">📖 Schritt-für-Schritt-Anleitung (auch für TalkBack)</h2>
            <ol class="guide-list">
                <li><strong>App-Store herunterladen:</strong> Tippe unter Schritt 1 auf <em>„F-Droid direkt herunterladen (APK)“</em> (oder auf <em>„Neo Store herunterladen“</em>, falls du Neo Store bevorzugst).</li>
                <li><strong>App-Store installieren:</strong> Öffne die heruntergeladene Datei in deinen Benachrichtigungen oder im Ordner <em>Downloads</em>. Wenn Android fragt, erlaube einmalig <em>„Aus dieser Quelle installieren“</em> und tippe anschließend auf <em>„Installieren“</em>.</li>
                <li><strong>Paketquelle mit 1 Klick eintragen:</strong> Kehre zu dieser Webseite zurück und tippe unter Schritt 2 auf <strong>„⚡ Mit 1 Klick in F-Droid / Neo Store hinzufügen“</strong>. Wähle F-Droid oder Neo Store aus und bestätige mit <em>„Hinzufügen“</em> bzw. <em>„OK“</em>.</li>
                <li><strong>Apps nutzen &amp; aktuell halten:</strong> Warte kurz, bis die App-Liste geladen ist. Danach findest du alle meine barrierefreien Apps direkt in der Suche und unter <em>Kategorien</em> und erhältst neue Updates automatisch.</li>
                <li><strong>Falls der 1-Klick-Link im Browser nicht öffnet:</strong> Tippe auf <em>„URL kopieren“</em>, öffne F-Droid oder Neo Store, gehe auf <em>Einstellungen → Paketquellen → + (Neue Quelle)</em>, füge die kopierte Adresse ein und speichere.</li>
            </ol>
        </section>

        <section aria-labelledby="apps-heading">
            <h2 id="apps-heading">📦 Enthaltene Apps ({app_count})</h2>
            <div class="app-grid" role="list">
                {app_cards_html}
            </div>
        </section>
    </main>

    <footer role="contentinfo">
        <p>Automatisch aktualisiert via Rust &amp; GitHub Actions • Barrierefrei gestaltet für Screenreader (TalkBack / NVDA).</p>
    </footer>

    <script>
        function copyRepoUrl() {{
            const url = "{full_copy_url}";
            const status = document.getElementById("copyStatus");
            navigator.clipboard.writeText(url).then(function() {{
                status.textContent = "✅ Paketquellen-URL inkl. Fingerprint wurde in die Zwischenablage kopiert!";
            }}).catch(function() {{
                status.textContent = "Bitte kopiere die Adresse manuell aus dem Textfeld unten.";
            }});
        }}
    </script>
</body>
</html>
"#,
        repo_url = repo_url,
        one_click_url = one_click_url,
        full_copy_url = full_copy_url,
        fingerprint = REPO_FINGERPRINT,
        app_count = apps_data.len(),
        app_cards_html = app_cards_html
    );

    let site_dir = base_dir.join("_site");
    let _ = fs::create_dir_all(&site_dir);
    let _ = fs::write(site_dir.join("index.html"), &html);
    let _ = fs::write(base_dir.join("index.html"), &html);
}

fn detect_repo_alias(keystore_path: &Path, keystore_pass: &str) -> Option<String> {
    if !keystore_path.exists() {
        return None;
    }
    if let Ok(output) = Command::new("keytool")
        .args([
            "-list",
            "-keystore",
            &keystore_path.to_string_lossy(),
            "-storepass",
            keystore_pass,
        ])
        .output()
    {
        if output.status.success() {
            let stdout = String::from_utf8_lossy(&output.stdout);
            for line in stdout.lines() {
                if line.contains("PrivateKeyEntry") || line.contains("trustedCertEntry") {
                    if let Some(alias) = line.split(',').next() {
                        let trimmed = alias.trim().to_string();
                        if !trimmed.is_empty() {
                            println!("Auto-detected repo key alias from keystore: '{}'", trimmed);
                            return Some(trimmed);
                        }
                    }
                }
            }
            // If no line has PrivateKeyEntry, default to fdroid
            return Some("fdroid".to_string());
        } else {
            let stderr = String::from_utf8_lossy(&output.stderr);
            println!("Warning: keytool -list failed on keystore: {}", stderr);
            return None;
        }
    }
    None
}

fn build_repository(base_dir: &Path) {
    println!("=== [Rust] Starting F-Droid Repository Builder ===");
    let apps_json_path = base_dir.join("apps.json");
    let fdroid_dir = base_dir.join("fdroid");
    let repo_dir = fdroid_dir.join("repo");
    let metadata_dir = fdroid_dir.join("metadata");

    let apps_raw = fs::read_to_string(&apps_json_path).expect("Failed to read apps.json");
    let mut apps_data: Vec<AppEntry> =
        serde_json::from_str(&apps_raw).expect("Failed to parse apps.json");

    let github_owner = env::var("GITHUB_REPOSITORY_OWNER")
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| GITHUB_USER_DEFAULT.to_string())
        .to_lowercase();
    let repo_full = env::var("GITHUB_REPOSITORY").unwrap_or_default();
    let repo_name = repo_full
        .split('/')
        .nth(1)
        .filter(|s| !s.is_empty())
        .unwrap_or(REPO_NAME_DEFAULT)
        .to_string();
    let repo_url = format!("https://{}.github.io/{}/fdroid/repo", github_owner, repo_name);

    let _ = fs::create_dir_all(&repo_dir);
    let _ = fs::create_dir_all(&metadata_dir);

    let keystore_path = fdroid_dir.join("repo-keystore.p12");
    let keystore_pass = env::var("FDROID_REPO_KEYSTORE_PASSWORD")
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "fdroid-Accessible-Store-Key-2026".to_string());
    let mut key_alias = env::var("FDROID_REPO_KEY_ALIAS")
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "fdroid".to_string());

    let app_keystore_path = fdroid_dir.join("app-release-keystore.jks");
    let app_keystore_pass = env::var("APP_RELEASE_KEYSTORE_PASSWORD")
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "LauriAndroid2026!".to_string());
    let app_key_alias = env::var("APP_RELEASE_KEY_ALIAS")
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "releasekey".to_string());

    if let Ok(app_ks_b64) = env::var("APP_RELEASE_KEYSTORE_BASE64") {
        let trimmed = app_ks_b64.trim();
        if !trimmed.is_empty() {
            match decode_base64_secret(trimmed) {
                Ok(decoded) => {
                    let _ = fs::write(&app_keystore_path, decoded);
                    println!("Restored official app release keystore from secret.");
                }
                Err(e) => {
                    panic!(
                        "Failed to decode APP_RELEASE_KEYSTORE_BASE64 secret: {}",
                        e
                    );
                }
            }
        }
    }

    let mut repo_keystore_from_secret = false;
    if let Ok(repo_ks_b64) = env::var("FDROID_REPO_KEYSTORE_BASE64") {
        let trimmed = repo_ks_b64.trim();
        if !trimmed.is_empty() {
            match decode_base64_secret(trimmed) {
                Ok(decoded) => {
                    fs::write(&keystore_path, decoded)
                        .expect("Failed to write persistent F-Droid repository keystore");
                    repo_keystore_from_secret = true;
                    println!("Restored persistent F-Droid repository keystore from secret.");
                }
                Err(e) => {
                    panic!(
                        "Failed to decode FDROID_REPO_KEYSTORE_BASE64 secret (refusing to regenerate repo key): {}",
                        e
                    );
                }
            }
        }
    }

    if keystore_path.exists() {
        match detect_repo_alias(&keystore_path, &keystore_pass) {
            Some(detected) => {
                key_alias = detected;
            }
            None => {
                if repo_keystore_from_secret {
                    panic!(
                        "Restored FDROID_REPO_KEYSTORE_BASE64 could not be verified with FDROID_REPO_KEYSTORE_PASSWORD. Refusing to regenerate keystore to protect repository fingerprint!"
                    );
                }
                println!("Warning: Local keystore cannot be verified with configured password. Removing to regenerate fresh PKCS12 keystore.");
                let _ = fs::remove_file(&keystore_path);
            }
        }
    }

    if !keystore_path.exists() {
        if env::var("GITHUB_ACTIONS").is_ok() {
            panic!(
                "No F-Droid repository keystore found in CI (FDROID_REPO_KEYSTORE_BASE64 missing). Refusing to generate an ephemeral keystore that would change the repo fingerprint!"
            );
        }
        println!(
            "Generating persistent PKCS12 keystore for F-Droid repo with alias '{}'...",
            key_alias
        );
        let _ = Command::new("keytool")
            .args([
                "-genkeypair",
                "-v",
                "-keystore",
                &keystore_path.to_string_lossy(),
                "-storetype",
                "PKCS12",
                "-storepass",
                &keystore_pass,
                "-keypass",
                &keystore_pass,
                "-alias",
                &key_alias,
                "-keyalg",
                "RSA",
                "-keysize",
                "4096",
                "-validity",
                "10000",
                "-dname",
                "CN=Lauju Barrierefreier App-Store, OU=Accessibility, O=Lauju1909, L=Berlin, ST=Berlin, C=DE",
            ])
            .status();
    }

    let config_yml = format!(
        r#"repo_url: "{repo_url}"
repo_name: "Lauju Barrierefreier App-Store"
repo_description: "Offizielles F-Droid Repository für barrierefreie Apps (TalkBack-optimiert)."
repo_icon: "icon.png"
archive_older: 0
local_copy_dir: "/tmp/fdroid"
keystore: "repo-keystore.p12"
repo_keyalias: "{key_alias}"
keystorepass: "{keystore_pass}"
keypass: "{keystore_pass}"
keydname: "CN=Lauju Barrierefreier App-Store, OU=Accessibility, O=Lauju1909, L=Berlin, ST=Berlin, C=DE"
"#,
        repo_url = repo_url,
        key_alias = key_alias,
        keystore_pass = keystore_pass
    );

    let config_path = fdroid_dir.join("config.yml");
    let _ = fs::write(&config_path, config_yml);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&config_path, fs::Permissions::from_mode(0o600));
    }

    create_fallback_icon(&fdroid_dir.join("icon.png"));
    create_fallback_icon(&repo_dir.join("icons").join("icon.png"));

    let site_icons_dir = base_dir.join("_site").join("icons");
    let _ = fs::create_dir_all(&site_icons_dir);

    // Track active latest APK filenames so cached APKs are reused and obsolete APKs are removed afterwards
    let active_apks = std::sync::Mutex::new(HashSet::<String>::new());
    let active_apks_ref = &active_apks;
    let repo_dir_ref = &repo_dir;
    let site_icons_dir_ref = &site_icons_dir;
    let github_owner_ref = &github_owner;
    let repo_name_ref = &repo_name;
    let app_keystore_path_ref = &app_keystore_path;
    let app_keystore_pass_ref = &app_keystore_pass;
    let app_key_alias_ref = &app_key_alias;

    std::thread::scope(|s| {
        for app in &mut apps_data {
            s.spawn(move || {
                let repo_full_name = app.repo.clone();
                let safe_repo_prefix = repo_full_name.replace('/', "_");

                let pkg_id = app
                    .id
                    .clone()
                    .or_else(|| app.package_name.clone())
                    .unwrap_or_else(|| safe_repo_prefix.clone());
                app.id = Some(pkg_id.clone());
                app.package_name = Some(pkg_id.clone());

                if let Some(rel_icon_path) = fetch_app_icon(
                    &repo_full_name,
                    app.icon.as_deref(),
                    site_icons_dir_ref,
                    &safe_repo_prefix,
                ) {
                    app.icon_url = Some(format!(
                        "https://{}.github.io/{}/{}",
                        github_owner_ref, repo_name_ref, rel_icon_path
                    ));
                }

                let releases = fetch_releases(&repo_full_name);
                let mut seen_tags = HashSet::new();

                for (rel_idx, rel) in releases.iter().enumerate() {
                    let tag = if rel.tag_name.is_empty() {
                        format!("v1.0.{}", rel_idx)
                    } else {
                        rel.tag_name.clone()
                    };
                    if seen_tags.contains(&tag) {
                        continue;
                    }

                    let Some(best_asset) = select_best_apk_asset(&rel.assets) else {
                        let has_any_apk = rel
                            .assets
                            .iter()
                            .any(|a| a.name.to_lowercase().ends_with(".apk"));
                        if has_any_apk {
                            println!(
                                "Skipping release {} for {} (only debug/unsigned APKs found)",
                                tag, repo_full_name
                            );
                        }
                        continue;
                    };

                    let dl_url = &best_asset.browser_download_url;
                    let safe_tag = tag.replace(['/', ' '], "_");
                    let dest_filename =
                        format!("{}_{}_{}", safe_repo_prefix, safe_tag, best_asset.name);
                    let dest_path = repo_dir_ref.join(&dest_filename);

                    // Cache hit: reuse already downloaded & signed APK without re-downloading or re-signing
                    let cached_ok = dest_path.exists()
                        && fs::metadata(&dest_path).map(|m| m.len() > 1000).unwrap_or(false);
                    if cached_ok {
                        println!("[cache-hit] Reusing signed APK {}", dest_filename);
                        app.release_tag = Some(tag.clone());
                        app.direct_apk_url = Some(dl_url.clone());
                        app.release_date = Some(rel.published_at.clone());
                        app.version_name = Some(tag.trim_start_matches('v').to_string());
                        if let Ok(mut set) = active_apks_ref.lock() {
                            set.insert(dest_filename);
                        }
                        seen_tags.insert(tag);
                        break;
                    }

                    if download_file(&best_asset.url, dl_url, &dest_path) {
                        app.release_tag = Some(tag.clone());
                        app.direct_apk_url = Some(dl_url.clone());
                        app.release_date = Some(rel.published_at.clone());
                        app.version_name = Some(tag.trim_start_matches('v').to_string());
                        if app_keystore_path_ref.exists() {
                            resign_apk_if_needed(
                                &dest_path,
                                app_keystore_path_ref,
                                app_keystore_pass_ref,
                                app_key_alias_ref,
                            );
                        }
                        if let Ok(mut set) = active_apks_ref.lock() {
                            set.insert(dest_filename);
                        }
                        seen_tags.insert(tag);
                        break;
                    }
                }
            });
        }
    });

    // Remove obsolete APKs from cache that are no longer the latest release
    if let Ok(keep) = active_apks.lock() {
        if let Ok(entries) = fs::read_dir(&repo_dir) {
            for entry in entries.flatten() {
                let p = entry.path();
                if p.extension()
                    .and_then(|e| e.to_str())
                    .map(|e| e.eq_ignore_ascii_case("apk"))
                    .unwrap_or(false)
                {
                    let fname = entry.file_name().to_string_lossy().to_string();
                    if !keep.contains(&fname) {
                        let _ = fs::remove_file(&p);
                    }
                }
            }
        }
    }

    println!("Running `fdroid update -c --create-metadata`...");
    let status = Command::new("fdroid")
        .args(["update", "-c", "--create-metadata"])
        .current_dir(&fdroid_dir)
        .status();

    let ok = status.map(|s| s.success()).unwrap_or(false);
    if !ok {
        println!("fdroid update returned non-zero, retrying without --create-metadata...");
        let retry_ok = Command::new("fdroid")
            .args(["update", "-c"])
            .current_dir(&fdroid_dir)
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if !retry_ok {
            panic!("`fdroid update` failed on both attempts; aborting to avoid deploying a broken repository.");
        }
    }

    // Extract index-v1.json from index-v1.jar if generated
    let jar_path = repo_dir.join("index-v1.jar");
    let json_extracted_path = repo_dir.join("index-v1.json");
    let _ = extract_index_json_from_jar(&jar_path, &json_extracted_path);

    // Remove keystore before staging
    if app_keystore_path.exists() {
        let _ = fs::remove_file(&app_keystore_path);
    }

    let site_dir = base_dir.join("_site");
    let _ = fs::create_dir_all(&site_dir);
    if let Ok(json_out) = serde_json::to_string_pretty(&apps_data) {
        let _ = fs::write(site_dir.join("apps.json"), json_out);
    }

    generate_landing_page(&apps_data, &repo_url, base_dir);

    let site_fdroid = site_dir.join("fdroid");
    if site_fdroid.exists() {
        let _ = fs::remove_dir_all(&site_fdroid);
    }
    let _ = fs::create_dir_all(&site_fdroid);

    // Publish only under _site/fdroid/repo/ (avoids 9x duplicate APK bloat in gh-pages)
    if repo_dir.exists() {
        let _ = copy_dir_recursive(&repo_dir, &site_fdroid.join("repo"));
    }
    let icon_src = fdroid_dir.join("icon.png");
    if icon_src.exists() {
        let _ = fs::copy(&icon_src, site_fdroid.join("icon.png"));
        let _ = fs::copy(&icon_src, site_dir.join("icon.png"));
    }

    let _ = fs::write(site_dir.join(".nojekyll"), "");
    println!("=== [Rust] Done! Static site and F-Droid repo generated in _site/ ===");
}

fn main() {
    let args: Vec<String> = env::args().collect();
    let mode = args.get(1).map(|s| s.as_str()).unwrap_or("all");

    let base_dir = env::current_dir().unwrap_or_else(|_| PathBuf::from("."));

    match mode {
        "patch" => patch_androguard_and_fdroid(),
        "build" => build_repository(&base_dir),
        _ => {
            patch_androguard_and_fdroid();
            build_repository(&base_dir);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_html_escape() {
        assert_eq!(
            html_escape(r#"A & B <tag attr="x" single='y'>"#),
            "A &amp; B &lt;tag attr=&quot;x&quot; single=&#x27;y&#x27;&gt;"
        );
    }

    #[test]
    fn test_build_fdroid_deeplink() {
        assert_eq!(
            build_fdroid_deeplink("https://lauju1909.github.io/fdroid-repo/fdroid/repo"),
            "fdroidrepos://lauju1909.github.io/fdroid-repo/fdroid/repo"
        );
        assert_eq!(
            build_fdroid_deeplink("http://example.com/repo"),
            "fdroidrepos://example.com/repo"
        );
        assert_eq!(
            build_fdroid_deeplink("example.com/repo"),
            "fdroidrepos://example.com/repo"
        );
    }

    #[test]
    fn test_decode_base64_secret_handles_whitespace() {
        let multiline = "SGVs\nbG8g\r\nV29y bGQ=\n";
        let decoded = decode_base64_secret(multiline).expect("should decode multiline base64");
        assert_eq!(decoded, b"Hello World");
    }

    #[test]
    fn test_patch_helpers_are_idempotent() {
        let axml = "    raise ResParserError('bad')\n    return 1";
        let once = patch_axml_content(axml);
        assert!(once.contains("pass # raise ResParserError('bad')"));
        assert_eq!(patch_axml_content(&once), once);

        let apk = "    raise APKError('bad')\n    return 1";
        let once = patch_apk_content(apk);
        assert!(once.contains("pass # raise APKError('bad')"));
        assert_eq!(patch_apk_content(&once), once);

        let update_py = "def scan():\n    apk = scan_apk(apkfile)\n    return apk";
        let (once, changed1) = patch_update_py_content(update_py);
        assert!(changed1);
        assert!(once.contains("    try:\n        apk = scan_apk(apkfile)"));
        let (twice, changed2) = patch_update_py_content(&once);
        assert!(!changed2);
        assert_eq!(twice, once);
    }

    #[test]
    fn test_select_best_apk_asset_filters_and_prioritizes() {
        let assets = vec![
            GitHubAsset {
                url: "".into(),
                name: "app-debug.apk".into(),
                browser_download_url: "https://example.com/debug.apk".into(),
            },
            GitHubAsset {
                url: "".into(),
                name: "app-release-unsigned.apk".into(),
                browser_download_url: "https://example.com/unsigned.apk".into(),
            },
            GitHubAsset {
                url: "".into(),
                name: "checksums.txt".into(),
                browser_download_url: "https://example.com/checksums.txt".into(),
            },
            GitHubAsset {
                url: "".into(),
                name: "generic.apk".into(),
                browser_download_url: "https://example.com/generic.apk".into(),
            },
            GitHubAsset {
                url: "".into(),
                name: "app-release.apk".into(),
                browser_download_url: "https://example.com/release.apk".into(),
            },
        ];

        let best = select_best_apk_asset(&assets).expect("should select release apk");
        assert_eq!(best.name, "app-release.apk");

        let debug_only = vec![assets[0].clone(), assets[1].clone()];
        assert!(select_best_apk_asset(&debug_only).is_none());
    }

    #[test]
    fn test_apps_json_schema_and_roundtrip() {
        let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let raw = fs::read_to_string(manifest_dir.join("apps.json"))
            .expect("apps.json must be readable");
        let apps: Vec<AppEntry> =
            serde_json::from_str(&raw).expect("apps.json must deserialize into Vec<AppEntry>");

        assert!(!apps.is_empty(), "apps.json must contain at least one app");

        let mut seen_ids = HashSet::new();
        for app in &apps {
            let id = app
                .id
                .as_deref()
                .expect("every app in apps.json must have an id");
            assert!(!id.trim().is_empty(), "app id must not be empty");
            assert!(
                seen_ids.insert(id.to_string()),
                "duplicate app id in apps.json: {}",
                id
            );
            assert!(
                app.repo.contains('/'),
                "app repo must be in owner/repo format: {}",
                app.repo
            );
            assert!(
                !app.name.trim().is_empty(),
                "app name must not be empty for {}",
                id
            );
            assert!(
                !app.extra.contains_key("paymentType"),
                "paymentType should deserialize into payment_type, not extra"
            );
            assert!(
                !app.extra.contains_key("isBeta"),
                "isBeta should deserialize into is_beta, not extra"
            );
        }

        let serialized = serde_json::to_string(&apps).expect("apps should serialize");
        assert!(
            !serialized.contains("\"payment_type\""),
            "serialized apps.json must not emit duplicate snake_case payment_type"
        );
        assert!(
            !serialized.contains("\"is_beta\""),
            "serialized apps.json must not emit duplicate snake_case is_beta"
        );
    }

    #[test]
    fn test_metadata_files_comply_with_agents_md() {
        let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let metadata_dir = manifest_dir.join("fdroid").join("metadata");

        let raw = fs::read_to_string(manifest_dir.join("apps.json"))
            .expect("apps.json must be readable");
        let apps: Vec<AppEntry> = serde_json::from_str(&raw).expect("apps.json must parse");

        // Every app in apps.json must have a metadata YAML file
        for app in &apps {
            let id = app.id.as_deref().expect("app id missing");
            let meta_path = metadata_dir.join(format!("{}.yml", id));
            assert!(
                meta_path.exists(),
                "Missing F-Droid metadata file for app {}: {:?}",
                id,
                meta_path
            );
        }

        // Every metadata YAML file must obey AGENTS.md rules
        let forbidden_prefixes = [
            "Builds:",
            "RepoType:",
            "CurrentVersion:",
            "CurrentVersionCode:",
        ];
        for entry in fs::read_dir(&metadata_dir).expect("read metadata dir") {
            let path = entry.expect("dir entry").path();
            if path.extension().and_then(|s| s.to_str()) != Some("yml") {
                continue;
            }
            let content = fs::read_to_string(&path).expect("read metadata yml");
            let first_line = content.lines().next().unwrap_or("");
            assert!(
                first_line.starts_with("Name: ") && first_line.len() > "Name: ".len(),
                "{:?} must start with 'Name: <App Title>' on line 1 (AGENTS.md)",
                path
            );
            for line in content.lines() {
                for forbidden in &forbidden_prefixes {
                    assert!(
                        !line.starts_with(forbidden),
                        "{:?} contains forbidden block '{}' (AGENTS.md)",
                        path,
                        forbidden
                    );
                }
            }
        }
    }
}
