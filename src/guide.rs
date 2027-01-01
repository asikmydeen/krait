//! `saanru guide`: the language on one page, and a page for each topic that needs more.

const PAGE: &str = include_str!("../docs/AGENT.md");

/// In the order the page names them.
const TOPICS: [(&str, &str); 15] = [
    ("vec", include_str!("../docs/guide/vec.md")),
    ("string", include_str!("../docs/guide/string.md")),
    ("map", include_str!("../docs/guide/map.md")),
    ("set", include_str!("../docs/guide/set.md")),
    ("io", include_str!("../docs/guide/io.md")),
    ("async", include_str!("../docs/guide/async.md")),
    ("ui", include_str!("../docs/guide/ui.md")),
    ("app", include_str!("../docs/guide/app.md")),
    ("ffi", include_str!("../docs/guide/ffi.md")),
    ("lib", include_str!("../docs/guide/lib.md")),
    ("registry", include_str!("../docs/guide/registry.md")),
    ("packages", include_str!("../docs/guide/packages.md")),
    ("contracts", include_str!("../docs/guide/contracts.md")),
    ("gpu", include_str!("../docs/guide/gpu.md")),
    ("compute", include_str!("../docs/guide/compute.md")),
];

/// How many topics can be asked for at a time.
pub const COUNT: usize = TOPICS.len();

/// The pages of `topics`, or the one page if there are none.
pub fn pages(topics: &[String]) -> Result<String, String> {
    if topics.is_empty() {
        return Ok(PAGE.to_string());
    }
    let page = |topic: &String| {
        let found = TOPICS.iter().find(|(name, _)| name == topic).map(|(_, page)| *page);
        found.ok_or_else(|| {
            let all: Vec<String> = TOPICS.iter().map(|(name, _)| format!("`{}`", name)).collect();
            format!("unknown topic `{}`; the topics are {}", topic, all.join(", "))
        })
    };
    Ok(topics.iter().map(page).collect::<Result<Vec<_>, _>>()?.join("\n"))
}
