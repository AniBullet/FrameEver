use std::collections::HashSet;

pub(crate) const BUNDLED: &str = include_str!("../../../CHANGELOG.md");
pub(crate) const MAX_HIGHLIGHTS: usize = 5;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Highlight {
    pub title: String,
    pub line: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Group {
    pub heading: String,
    pub items: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Notes {
    pub headline: String,
    pub headline_en: String,
    pub highlights: Vec<Highlight>,
    pub highlights_en: Vec<Highlight>,
    pub groups: Vec<Group>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Section {
    pub version: String,
    pub date: String,
    pub notes: Notes,
}

pub(crate) fn parse(text: &str) -> Vec<Section> {
    let text = text.replace("\r\n", "\n");
    let mut sections: Vec<(Section, String)> = Vec::new();
    for line in text.lines() {
        if let Some(heading) = line.strip_prefix("## ") {
            let (version, date) = heading.split_once('—').unwrap_or((heading, ""));
            sections.push((
                Section {
                    version: version.trim().trim_matches(['[', ']']).to_string(),
                    date: date.trim().to_string(),
                    notes: Notes::default(),
                },
                String::new(),
            ));
        } else if let Some((_, body)) = sections.last_mut() {
            body.push_str(line);
            body.push('\n');
        }
    }
    sections
        .into_iter()
        .map(|(mut section, body)| {
            section.notes = parse_notes(&body);
            section
        })
        .collect()
}

#[derive(Clone, Copy)]
enum Block {
    Preamble,
    Highlights,
    HighlightsEn,
    Group,
}

pub(crate) fn parse_notes(body: &str) -> Notes {
    let mut notes = Notes::default();
    let mut block = Block::Preamble;
    let mut headline: Vec<String> = Vec::new();
    let mut headline_en: Vec<String> = Vec::new();
    for line in body.replace("\r\n", "\n").lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed == "---" {
            continue;
        }
        if let Some(heading) = trimmed.strip_prefix("### ") {
            let heading = heading.trim();
            block = match heading {
                "亮点" => Block::Highlights,
                "Highlights" => Block::HighlightsEn,
                _ => {
                    notes.groups.push(Group {
                        heading: heading.to_string(),
                        items: Vec::new(),
                    });
                    Block::Group
                }
            };
            continue;
        }
        let bullet = trimmed
            .strip_prefix("- ")
            .or_else(|| trimmed.strip_prefix("* "));
        match block {
            Block::Preamble => match bullet {
                Some(item) => {
                    if notes.groups.is_empty() {
                        notes.groups.push(Group::default());
                    }
                    notes.groups[0].items.push(plain(item));
                    block = Block::Group;
                }
                None => headline.push(plain(trimmed)),
            },
            Block::Highlights => {
                if let Some(highlight) = bullet.and_then(highlight) {
                    notes.highlights.push(highlight);
                }
            }
            Block::HighlightsEn => match bullet {
                Some(item) => {
                    if let Some(highlight) = highlight(item) {
                        notes.highlights_en.push(highlight);
                    }
                }
                None => headline_en.push(plain(trimmed)),
            },
            Block::Group => {
                if let Some(group) = notes.groups.last_mut() {
                    group.items.push(plain(bullet.unwrap_or(trimmed)));
                }
            }
        }
    }
    notes.headline = headline.join(" ");
    notes.headline_en = headline_en.join(" ");
    notes
}

fn highlight(item: &str) -> Option<Highlight> {
    let rest = item.trim().strip_prefix("**")?;
    let (title, rest) = rest.split_once("**")?;
    let line = rest.trim_start().strip_prefix(['：', ':'])?.trim();
    (!title.trim().is_empty() && !line.is_empty()).then(|| Highlight {
        title: title.trim().to_string(),
        line: plain(line),
    })
}

fn plain(text: &str) -> String {
    let mut text = text.replace("**", "").replace('`', "");
    while let (Some(open), Some(mid)) = (text.find('['), text.find("](")) {
        let Some(close) = text[mid..].find(')').map(|offset| mid + offset) else {
            break;
        };
        if open >= mid {
            break;
        }
        let label = text[open + 1..mid].to_string();
        text.replace_range(open..=close, &label);
    }
    text.trim().to_string()
}

impl Notes {
    pub(crate) fn highlights_for(&self, english: bool) -> &[Highlight] {
        let list = if english && !self.highlights_en.is_empty() {
            &self.highlights_en
        } else {
            &self.highlights
        };
        &list[..list.len().min(MAX_HIGHLIGHTS)]
    }

    pub(crate) fn headline_for(&self, english: bool) -> &str {
        if english && !self.headline_en.is_empty() {
            &self.headline_en
        } else {
            &self.headline
        }
    }

    pub(crate) fn change_count(&self) -> usize {
        self.groups.iter().map(|group| group.items.len()).sum()
    }
}

pub(crate) fn section_for<'a>(sections: &'a [Section], version: &str) -> Option<&'a Section> {
    sections.iter().find(|section| section.version == version)
}

pub(crate) const FIRST_VISIBLE: usize = 4;
pub(crate) const GROUP_PREVIEW: usize = 3;

#[derive(Clone, Debug, Default)]
pub(crate) struct Expanded {
    pub open: HashSet<String>,
    pub more: HashSet<String>,
    pub older: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct GroupView {
    pub key: String,
    pub heading: String,
    pub count: usize,
    pub shown: Vec<String>,
    pub hidden: usize,
    pub expanded: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct EntryView {
    pub version: String,
    pub date: String,
    pub headline: String,
    pub installed: bool,
    pub open: bool,
    pub highlights: Vec<Highlight>,
    pub groups: Vec<GroupView>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct View {
    pub entries: Vec<EntryView>,
    pub older_hidden: usize,
}

pub(crate) fn newest_version() -> Option<String> {
    parse(BUNDLED)
        .into_iter()
        .next()
        .map(|section| section.version)
}

pub(crate) fn display_date(date: &str, english: bool) -> String {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let mut parts = date.split('-').map(|part| part.parse::<usize>().ok());
    match (
        english,
        parts.next().flatten(),
        parts.next().flatten(),
        parts.next().flatten(),
    ) {
        (true, Some(year), Some(month @ 1..=12), Some(day)) => {
            format!("{day} {} {year}", MONTHS[month - 1])
        }
        _ => date.to_string(),
    }
}

pub(crate) fn view(
    sections: &[Section],
    installed: &str,
    media_version: &str,
    english: bool,
    state: &Expanded,
) -> View {
    let visible = if state.older {
        sections.len()
    } else {
        sections.len().min(FIRST_VISIBLE)
    };
    let entries = sections[..visible]
        .iter()
        .map(|section| {
            let open = state.open.contains(&section.version);
            let notes = &section.notes;
            EntryView {
                version: section.version.clone(),
                date: section.date.clone(),
                headline: notes.headline_for(english).to_string(),
                installed: section.version == installed,
                open,
                highlights: if open && section.version == media_version {
                    notes.highlights_for(english).to_vec()
                } else {
                    Vec::new()
                },
                groups: if open {
                    notes
                        .groups
                        .iter()
                        .map(|group| group_view(&section.version, group, state))
                        .collect()
                } else {
                    Vec::new()
                },
            }
        })
        .collect();
    View {
        entries,
        older_hidden: sections.len() - visible,
    }
}

fn group_view(version: &str, group: &Group, state: &Expanded) -> GroupView {
    let key = format!("{version}:{}", group.heading);
    let expanded = state.more.contains(&key);
    let shown = if expanded {
        group.items.len()
    } else {
        group.items.len().min(GROUP_PREVIEW)
    };
    GroupView {
        heading: group.heading.clone(),
        count: group.items.len(),
        shown: group.items[..shown].to_vec(),
        hidden: group.items.len() - shown,
        expanded,
        key,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "# Changelog

intro

---

## [1.2.0] — 未发布

对比轨来了。

### 亮点
- **对比轨**：主轨下方再放一个片段
- **空白项目**：不用先录制就能新建，预设里有 **8 个风格**

### Highlights
Compare two clips.

- **Comparison track**: play a second clip under the main track
- **Blank projects**: start without a recording

### 新增
- 对比轨：在主轨下方播放第二个片段
- 新建空白项目，见 [说明](https://example.com)

### 修复
- 字形丢失 `atlas`

---

## [1.1.6] — 2026-12-01

录制区域可以跨多块显示器。

### 新增
- 跨屏框选

---

## [1.0.0] — 2026-11-19
- 旧格式的一行
";

    #[test]
    fn versions_dates_and_headlines_are_read() {
        let sections = parse(SAMPLE);
        assert_eq!(sections.len(), 3);
        assert_eq!(sections[0].version, "1.2.0");
        assert_eq!(sections[0].date, "未发布");
        assert_eq!(sections[0].notes.headline, "对比轨来了。");
        assert_eq!(sections[1].version, "1.1.6");
        assert_eq!(sections[1].date, "2026-12-01");
        assert_eq!(sections[1].notes.headline, "录制区域可以跨多块显示器。");
    }

    #[test]
    fn highlights_are_read_in_both_languages() {
        let notes = &parse(SAMPLE)[0].notes;
        assert_eq!(
            notes.highlights,
            vec![
                Highlight {
                    title: "对比轨".into(),
                    line: "主轨下方再放一个片段".into()
                },
                Highlight {
                    title: "空白项目".into(),
                    line: "不用先录制就能新建，预设里有 8 个风格".into()
                },
            ]
        );
        assert_eq!(notes.highlights_en.len(), 2);
        assert_eq!(notes.highlights_en[0].title, "Comparison track");
        assert_eq!(notes.highlights_en[1].line, "start without a recording");
        assert_eq!(notes.headline_en, "Compare two clips.");
    }

    #[test]
    fn the_ui_language_picks_its_block_and_falls_back_to_chinese() {
        let notes = &parse(SAMPLE)[0].notes;
        assert_eq!(notes.highlights_for(true)[0].title, "Comparison track");
        assert_eq!(notes.highlights_for(false)[0].title, "对比轨");
        assert_eq!(notes.headline_for(true), "Compare two clips.");
        assert_eq!(notes.headline_for(false), "对比轨来了。");
        let without_english = parse_notes("概括\n\n### 亮点\n- **一**：甲\n");
        assert_eq!(without_english.highlights_for(true)[0].title, "一");
        assert_eq!(without_english.headline_for(true), "概括");
    }

    #[test]
    fn groups_keep_their_headings_and_drop_markdown() {
        let notes = &parse(SAMPLE)[0].notes;
        assert_eq!(notes.groups.len(), 2);
        assert_eq!(notes.groups[0].heading, "新增");
        assert_eq!(
            notes.groups[0].items,
            vec![
                "对比轨：在主轨下方播放第二个片段".to_string(),
                "新建空白项目，见 说明".to_string(),
            ]
        );
        assert_eq!(notes.groups[1].heading, "修复");
        assert_eq!(notes.groups[1].items, vec!["字形丢失 atlas".to_string()]);
        assert_eq!(notes.change_count(), 3);
    }

    #[test]
    fn a_section_without_highlights_has_none_and_old_bullets_form_one_group() {
        let sections = parse(SAMPLE);
        assert!(sections[1].notes.highlights.is_empty());
        assert!(sections[1].notes.highlights_for(true).is_empty());
        assert_eq!(sections[2].version, "1.0.0");
        assert_eq!(sections[2].notes.groups.len(), 1);
        assert_eq!(sections[2].notes.groups[0].heading, "");
        assert_eq!(sections[2].notes.groups[0].items, vec!["旧格式的一行"]);
    }

    #[test]
    fn highlights_stop_at_five() {
        let lines: String = (0..7)
            .map(|index| format!("- **标题{index}**：一句话\n"))
            .collect();
        let notes = parse_notes(&format!("### 亮点\n{lines}"));
        assert_eq!(notes.highlights_for(false).len(), MAX_HIGHLIGHTS);
    }

    #[test]
    fn release_notes_without_a_version_heading_parse_the_same_way() {
        let body = "概括。\n\n### 亮点\n- **甲**：乙\n\n### 改进\n- 一\n- 二\n";
        let notes = parse_notes(body);
        assert_eq!(notes.headline, "概括。");
        assert_eq!(notes.highlights.len(), 1);
        assert_eq!(notes.groups[0].items.len(), 2);
    }

    #[test]
    fn a_crlf_changelog_parses_like_an_lf_one() {
        let crlf = SAMPLE.replace('\n', "\r\n");
        assert_eq!(parse(&crlf), parse(SAMPLE));
    }

    #[test]
    fn a_version_is_found_by_its_number() {
        let sections = parse(SAMPLE);
        assert_eq!(
            section_for(&sections, "1.1.6").map(|section| section.date.as_str()),
            Some("2026-12-01")
        );
        assert!(section_for(&sections, "9.9.9").is_none());
    }

    #[test]
    fn dates_read_day_month_year_in_english_and_stay_iso_in_chinese() {
        assert_eq!(display_date("2026-12-01", true), "1 Dec 2026");
        assert_eq!(display_date("2026-12-01", false), "2026-12-01");
        assert_eq!(display_date("2026-05-xx", true), "2026-05-xx");
    }

    fn many_versions() -> Vec<Section> {
        (0..6)
            .map(|index| Section {
                version: format!("1.{}.0", 6 - index),
                date: "2026-12-01".into(),
                notes: parse_notes(&format!(
                    "概括{index}。

### 新增
- 一
- 二
- 三
- 四
- 五

### 修复
- 甲
"
                )),
            })
            .collect()
    }

    fn opened(version: &str) -> Expanded {
        Expanded {
            open: HashSet::from([version.to_string()]),
            ..Expanded::default()
        }
    }

    #[test]
    fn the_installed_version_is_the_only_one_marked() {
        let sections = many_versions();
        let built = view(&sections, "1.5.0", "", false, &Expanded::default());
        let marked: Vec<_> = built
            .entries
            .iter()
            .filter(|entry| entry.installed)
            .map(|entry| entry.version.as_str())
            .collect();
        assert_eq!(marked, vec!["1.5.0"]);
        let none = view(&sections, "9.9.9", "", false, &Expanded::default());
        assert!(none.entries.iter().all(|entry| !entry.installed));
    }

    #[test]
    fn four_versions_show_first_and_the_rest_wait_behind_older_versions() {
        let sections = many_versions();
        let built = view(&sections, "1.6.0", "", false, &Expanded::default());
        assert_eq!(built.entries.len(), FIRST_VISIBLE);
        assert_eq!(built.older_hidden, 2);
        assert_eq!(built.entries[0].version, "1.6.0");
        let all = view(
            &sections,
            "1.6.0",
            "",
            false,
            &Expanded {
                older: true,
                ..Expanded::default()
            },
        );
        assert_eq!(all.entries.len(), 6);
        assert_eq!(all.older_hidden, 0);
    }

    #[test]
    fn only_the_versions_in_the_open_set_show_their_groups() {
        let sections = many_versions();
        let built = view(&sections, "1.6.0", "", false, &opened("1.6.0"));
        assert!(built.entries[0].open);
        assert_eq!(built.entries[0].groups.len(), 2);
        assert!(!built.entries[1].open);
        assert!(built.entries[1].groups.is_empty());
        assert_eq!(built.entries[1].headline, "概括1。");
    }

    #[test]
    fn a_group_shows_three_lines_and_counts_the_rest() {
        let sections = many_versions();
        let built = view(&sections, "1.6.0", "", false, &opened("1.6.0"));
        let group = &built.entries[0].groups[0];
        assert_eq!(group.heading, "新增");
        assert_eq!(group.count, 5);
        assert_eq!(group.shown.len(), GROUP_PREVIEW);
        assert_eq!(group.hidden, 2);
        assert!(!group.expanded);
        let short = &built.entries[0].groups[1];
        assert_eq!((short.shown.len(), short.hidden), (1, 0));
        let mut state = opened("1.6.0");
        state.more.insert(group.key.clone());
        let more = view(&sections, "1.6.0", "", false, &state);
        let group = &more.entries[0].groups[0];
        assert_eq!((group.shown.len(), group.hidden), (5, 0));
        assert!(group.expanded);
    }

    #[test]
    fn highlights_come_only_with_the_version_that_has_media() {
        let mut sections = many_versions();
        sections[0].notes = parse_notes(
            "概括。

### 亮点
- **甲**：乙

### Highlights
- **A**: b
",
        );
        sections[1].notes = parse_notes(
            "概括。

### 亮点
- **丙**：丁
",
        );
        let mut state = opened("1.6.0");
        state.open.insert("1.5.0".into());
        let built = view(&sections, "1.6.0", "1.6.0", true, &state);
        assert_eq!(built.entries[0].highlights[0].title, "A");
        assert!(built.entries[1].highlights.is_empty());
        let chinese = view(&sections, "1.6.0", "1.6.0", false, &state);
        assert_eq!(chinese.entries[0].highlights[0].title, "甲");
    }

    #[test]
    fn the_english_headline_is_used_in_english() {
        let mut sections = many_versions();
        sections[0].notes = parse_notes(
            "概括。

### Highlights
English headline.

- **A**: b
",
        );
        let english = view(&sections, "1.6.0", "", true, &Expanded::default());
        assert_eq!(english.entries[0].headline, "English headline.");
        let chinese = view(&sections, "1.6.0", "", false, &Expanded::default());
        assert_eq!(chinese.entries[0].headline, "概括。");
    }

    #[test]
    fn the_bundled_changelog_has_five_highlights_for_the_version_with_clips() {
        let sections = parse(BUNDLED);
        let newest = &section_for(&sections, crate::whats_new_clip::VERSION)
            .expect("the version with clips is in the changelog")
            .notes;
        assert_eq!(newest.highlights.len(), MAX_HIGHLIGHTS);
        assert_eq!(newest.highlights_en.len(), MAX_HIGHLIGHTS);
        assert!(!newest.headline.is_empty());
        assert!(!newest.headline_en.is_empty());
        assert!(newest.groups.iter().any(|group| group.heading == "新增"));
        assert!(sections.len() > 10);
    }
}
