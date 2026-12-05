use std::{
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

use figment::{
    Figment,
    providers::{Format, Serialized},
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};

// figment's built-in TOML provider uses toml 0.8; loading through the same toml
// crate as validate_toml keeps validation and loading on one TOML grammar.
struct Toml;

impl Format for Toml {
    type Error = toml::de::Error;
    const NAME: &'static str = "TOML";

    fn from_str<T: DeserializeOwned>(string: &str) -> Result<T, Self::Error> {
        toml::from_str(string)
    }
}

#[derive(Debug, Default, Deserialize, Serialize)]
pub struct Settings {
    #[serde(default)]
    pub network: Network,
    #[serde(default)]
    pub cache: Cache,
    #[serde(default)]
    pub auth: Auth,
    #[serde(default)]
    pub ignore: Ignore,
    #[serde(default)]
    pub fix: Fix,
    #[serde(default)]
    pub output: Output,
}
#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub struct Network {
    #[serde(default = "default_concurrency")]
    pub max_concurrency: u16,
    #[serde(default = "default_per_host")]
    pub per_host: u16,
    #[serde(
        default = "default_timeout",
        deserialize_with = "duration",
        serialize_with = "serialize_duration"
    )]
    pub timeout: Duration,
    #[serde(default = "default_retries")]
    pub retries: u8,
    #[serde(default)]
    pub user_agent: Option<String>,
}
#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub struct Cache {
    #[serde(
        default = "default_ttl",
        deserialize_with = "duration",
        serialize_with = "serialize_duration"
    )]
    pub ttl: Duration,
    #[serde(default)]
    pub dir: Option<PathBuf>,
}
#[derive(Debug, Deserialize, Serialize)]
pub struct Auth {
    #[serde(default = "default_auth")]
    pub auth: String,
    #[serde(default = "default_browser")]
    pub browser: String,
}
#[derive(Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub struct Ignore {
    #[serde(default)]
    pub local_links: bool,
    #[serde(default)]
    pub exclude_url: Vec<String>,
    #[serde(default)]
    pub exclude_domain: Vec<String>,
    #[serde(default)]
    pub exclude: Vec<String>,
}
#[derive(Debug, Default, Deserialize, Serialize)]
pub struct Fix {
    #[serde(default)]
    pub write: bool,
    #[serde(default)]
    pub backup: bool,
    #[serde(default)]
    pub copy: bool,
}
#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub struct Output {
    #[serde(default = "default_confidence")]
    pub fail_on: String,
}
impl Default for Network {
    fn default() -> Self {
        Self {
            max_concurrency: default_concurrency(),
            per_host: default_per_host(),
            timeout: default_timeout(),
            retries: default_retries(),
            user_agent: None,
        }
    }
}
impl Default for Cache {
    fn default() -> Self {
        Self {
            ttl: default_ttl(),
            dir: None,
        }
    }
}
impl Default for Auth {
    fn default() -> Self {
        Self {
            auth: default_auth(),
            browser: default_browser(),
        }
    }
}
impl Default for Output {
    fn default() -> Self {
        Self {
            fail_on: default_confidence(),
        }
    }
}
fn default_concurrency() -> u16 {
    128
}
fn default_per_host() -> u16 {
    4
}
fn default_timeout() -> Duration {
    Duration::from_secs(20)
}
fn default_retries() -> u8 {
    2
}
fn default_ttl() -> Duration {
    Duration::from_secs(24 * 60 * 60)
}
fn default_auth() -> String {
    "off".into()
}
fn default_browser() -> String {
    "auto".into()
}
fn default_confidence() -> String {
    "suspect".into()
}
fn duration<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Duration, D::Error> {
    let value = String::deserialize(deserializer)?;
    humantime::parse_duration(&value).map_err(serde::de::Error::custom)
}
fn serialize_duration<S: serde::Serializer>(
    value: &Duration,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(&humantime::format_duration(*value).to_string())
}

pub fn resolve(scan_path: &Path) -> Result<Settings, String> {
    let toml = discover(scan_path)?;
    let mut figment = Figment::from(Serialized::defaults(Settings::default()));
    if let Some(path) = toml {
        figment = figment.merge(Toml::file(path));
    }
    let mut settings: Settings = figment.extract().map_err(|error| error.to_string())?;
    let configured_auth = settings.auth.auth.clone();
    // Authentication reads browser cookies, so repository configuration cannot
    // raise that privilege boundary; only the CLI or environment may opt in.
    settings.auth.auth = default_auth();
    apply_env(&mut settings)?;
    validate(&settings)?;
    if std::env::var_os("STALELINK_AUTH_AUTH").is_none()
        && !matches!(configured_auth.as_str(), "off" | "cookies" | "browser")
    {
        return Err(format!("invalid auth.auth value: {configured_auth}"));
    }
    Ok(settings)
}

fn validate(settings: &Settings) -> Result<(), String> {
    if !matches!(settings.auth.auth.as_str(), "off" | "cookies" | "browser") {
        return Err(format!("invalid auth.auth value: {}", settings.auth.auth));
    }
    if !matches!(
        settings.auth.browser.as_str(),
        "auto" | "chrome" | "edge" | "brave" | "chromium" | "firefox"
    ) {
        return Err(format!(
            "invalid auth.browser value: {}",
            settings.auth.browser
        ));
    }
    if let Some(agent) = &settings.network.user_agent
        && !valid_user_agent(agent)
    {
        return Err(format!("invalid network.user-agent value: {agent:?}"));
    }
    Ok(())
}

pub fn valid_user_agent(value: &str) -> bool {
    reqwest::header::HeaderValue::from_str(value).is_ok()
}

fn apply_env(settings: &mut Settings) -> Result<(), String> {
    // This table is the complete public environment configuration surface.
    for (name, key) in ENV_SETTINGS {
        let Ok(value) = std::env::var(name) else {
            continue;
        };
        match *key {
            "network.max-concurrency" => settings.network.max_concurrency = parse(name, &value)?,
            "network.per-host" => settings.network.per_host = parse(name, &value)?,
            "network.timeout" => settings.network.timeout = parse_duration(name, &value)?,
            "network.retries" => settings.network.retries = parse(name, &value)?,
            "network.user-agent" => settings.network.user_agent = Some(value),
            "cache.ttl" => settings.cache.ttl = parse_duration(name, &value)?,
            "cache.dir" => settings.cache.dir = Some(value.into()),
            "auth.auth" => settings.auth.auth = value,
            "auth.browser" => settings.auth.browser = value,
            "ignore.local-links" => settings.ignore.local_links = parse(name, &value)?,
            "ignore.exclude" => settings.ignore.exclude = parse_list(&value),
            "ignore.exclude-url" => settings.ignore.exclude_url = parse_list(&value),
            "ignore.exclude-domain" => settings.ignore.exclude_domain = parse_list(&value),
            "fix.write" => settings.fix.write = parse(name, &value)?,
            "fix.backup" => settings.fix.backup = parse(name, &value)?,
            "fix.copy" => settings.fix.copy = parse(name, &value)?,
            "output.fail-on" => settings.output.fail_on = value,
            _ => unreachable!("environment mapping must use a supported setting"),
        }
    }
    Ok(())
}

const ENV_SETTINGS: &[(&str, &str)] = &[
    (
        "STALELINK_NETWORK_MAX_CONCURRENCY",
        "network.max-concurrency",
    ),
    ("STALELINK_NETWORK_PER_HOST", "network.per-host"),
    ("STALELINK_NETWORK_TIMEOUT", "network.timeout"),
    ("STALELINK_NETWORK_RETRIES", "network.retries"),
    ("STALELINK_NETWORK_USER_AGENT", "network.user-agent"),
    ("STALELINK_CACHE_TTL", "cache.ttl"),
    ("STALELINK_CACHE_DIR", "cache.dir"),
    ("STALELINK_AUTH_AUTH", "auth.auth"),
    ("STALELINK_AUTH_BROWSER", "auth.browser"),
    ("STALELINK_IGNORE_LOCAL_LINKS", "ignore.local-links"),
    ("STALELINK_IGNORE_EXCLUDE", "ignore.exclude"),
    ("STALELINK_IGNORE_EXCLUDE_URL", "ignore.exclude-url"),
    ("STALELINK_IGNORE_EXCLUDE_DOMAIN", "ignore.exclude-domain"),
    ("STALELINK_FIX_WRITE", "fix.write"),
    ("STALELINK_FIX_BACKUP", "fix.backup"),
    ("STALELINK_FIX_COPY", "fix.copy"),
    ("STALELINK_OUTPUT_FAIL_ON", "output.fail-on"),
];

fn parse<T: std::str::FromStr>(name: &str, value: &str) -> Result<T, String> {
    value.parse().map_err(|_| format!("invalid {name}"))
}

fn parse_duration(name: &str, value: &str) -> Result<Duration, String> {
    humantime::parse_duration(value).map_err(|error| format!("invalid {name}: {error}"))
}

fn parse_list(value: &str) -> Vec<String> {
    value
        .split(',')
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(ToOwned::to_owned)
        .collect()
}

fn discover(scan_path: &Path) -> Result<Option<PathBuf>, String> {
    let mut directory = if scan_path.is_dir() {
        scan_path.to_path_buf()
    } else {
        scan_path
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .to_path_buf()
    };
    loop {
        let candidate = directory.join("stalelink.toml");
        if candidate.is_file() {
            validate_toml(&candidate)?;
            return Ok(Some(candidate));
        }
        if !directory.pop() {
            return Ok(None);
        }
    }
}

fn validate_toml(path: &Path) -> Result<(), String> {
    let source =
        fs::read_to_string(path).map_err(|error| format!("reading {}: {error}", path.display()))?;
    let table: toml::Table = source
        .parse()
        .map_err(|error| format!("parsing {}: {error}", path.display()))?;
    let known = [
        (
            "network",
            [
                "max-concurrency",
                "per-host",
                "timeout",
                "retries",
                "user-agent",
            ]
            .as_slice(),
        ),
        ("cache", ["ttl", "dir"].as_slice()),
        ("auth", ["auth", "browser"].as_slice()),
        (
            "ignore",
            ["local-links", "exclude-url", "exclude-domain", "exclude"].as_slice(),
        ),
        ("fix", ["write", "backup", "copy"].as_slice()),
        ("output", ["fail-on"].as_slice()),
    ];
    for (section, content) in &table {
        let Some((_, keys)) = known.iter().find(|(name, _)| *name == section) else {
            return Err(unknown(section, known.iter().map(|(name, _)| *name)));
        };
        let Some(values) = content.as_table() else {
            return Err(format!("config section [{section}] must be a table"));
        };
        for key in values.keys() {
            if !keys.contains(&key.as_str()) {
                return Err(unknown(
                    &format!("{section}.{key}"),
                    keys.iter().copied().map(|key| format!("{section}.{key}")),
                ));
            }
        }
    }
    Ok(())
}
fn unknown<I: IntoIterator<Item = S>, S: AsRef<str>>(value: &str, known: I) -> String {
    let suggestion = known
        .into_iter()
        .min_by_key(|candidate| distance(value, candidate.as_ref()))
        .map(|candidate| candidate.as_ref().to_owned());
    format!(
        "unknown configuration key `{value}`{}",
        suggestion.map_or_else(String::new, |key| format!("; did you mean `{key}`?"))
    )
}
fn distance(left: &str, right: &str) -> usize {
    let mut row: Vec<usize> = (0..=right.len()).collect();
    for (i, a) in left.bytes().enumerate() {
        let mut diagonal = row[0];
        row[0] = i + 1;
        for (j, b) in right.bytes().enumerate() {
            let above = row[j + 1];
            row[j + 1] = (diagonal + usize::from(a != b))
                .min(row[j] + 1)
                .min(above + 1);
            diagonal = above;
        }
    }
    row[right.len()]
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn edit_distance_finds_nearest_key() {
        assert!(
            unknown("network.timout", ["network.timeout", "network.retries"])
                .contains("network.timeout")
        );
    }

    #[test]
    fn toml_1_1_syntax_is_validated_and_loaded_by_the_same_parser() {
        let directory = tempfile::tempdir().unwrap();
        fs::write(
            directory.path().join("stalelink.toml"),
            "network = {\n  retries = 4,\n  user-agent = \"a\\x41b\",\n}\n",
        )
        .unwrap();
        let settings = resolve(directory.path()).unwrap();
        assert_eq!(settings.network.retries, 4);
        assert_eq!(settings.network.user_agent.as_deref(), Some("aAb"));
    }

    #[test]
    fn nearest_config_is_discovered_upward() {
        let directory = tempfile::tempdir().unwrap();
        let nested = directory.path().join("nested");
        fs::create_dir(&nested).unwrap();
        fs::write(
            directory.path().join("stalelink.toml"),
            "[network]\nretries = 7\n",
        )
        .unwrap();
        assert_eq!(resolve(&nested).unwrap().network.retries, 7);
    }

    #[test]
    fn discovery_uses_a_file_parent_and_the_first_scan_path() {
        let directory = tempfile::tempdir().unwrap();
        let first = directory.path().join("first");
        let second = directory.path().join("second");
        fs::create_dir(&first).unwrap();
        fs::create_dir(&second).unwrap();
        fs::write(first.join("stalelink.toml"), "[network]\nretries = 3\n").unwrap();
        fs::write(second.join("stalelink.toml"), "[network]\nretries = 9\n").unwrap();
        let file = first.join("note.txt");
        fs::write(&file, "").unwrap();
        assert_eq!(resolve(&file).unwrap().network.retries, 3);
        assert_eq!(resolve(&first).unwrap().network.retries, 3);
    }

    #[test]
    fn auth_defaults_off_and_repository_config_cannot_enable_it() {
        let directory = tempfile::tempdir().unwrap();
        assert_eq!(resolve(directory.path()).unwrap().auth.auth, "off");
        fs::write(
            directory.path().join("stalelink.toml"),
            "[auth]\nauth = \"cookies\"\n",
        )
        .unwrap();
        assert_eq!(resolve(directory.path()).unwrap().auth.auth, "off");
    }
}
