//! Names inside an ```` ```html ```` block: tags after `<`, attributes inside a
//! tag and property names inside a style. Values are left to the writer.

const TAGS: &str = "a abbr address article aside audio b blockquote body br button \
canvas caption cite code col colgroup data datalist dd del details dfn dialog div dl dt \
em embed fieldset figcaption figure footer form h1 h2 h3 h4 h5 h6 head header hgroup hr \
html i iframe img input ins kbd label legend li link main map mark menu meta meter nav \
noscript object ol optgroup option output p picture pre progress q rp rt ruby s samp \
script search section select slot small source span strong style sub summary sup svg \
table tbody td template textarea tfoot th thead time title tr track u ul var video wbr";

const ATTRIBUTES: &str = "accesskey autofocus class contenteditable dir draggable hidden \
id inert lang popover role spellcheck style tabindex title translate aria-hidden \
aria-label aria-describedby aria-live data-";

/// Attributes that only some tags take.
const OF_TAG: &[(&str, &str)] = &[
    ("a", "href target rel download hreflang type referrerpolicy"),
    ("audio", "src controls autoplay loop muted preload"),
    ("button", "type disabled name value form popovertarget"),
    ("details", "open name"),
    ("dialog", "open"),
    (
        "form",
        "action method enctype autocomplete novalidate target name",
    ),
    (
        "iframe",
        "src srcdoc sandbox allow width height loading name",
    ),
    ("img", "src alt width height loading srcset sizes decoding"),
    (
        "input",
        "type name value placeholder required disabled readonly checked min max step \
         minlength maxlength pattern autocomplete multiple accept list form",
    ),
    ("label", "for"),
    ("link", "href rel type media sizes as crossorigin"),
    ("meta", "name content charset property http-equiv"),
    ("ol", "start reversed type"),
    ("option", "value selected disabled label"),
    ("progress", "value max"),
    (
        "script",
        "src type defer async nomodule integrity crossorigin",
    ),
    ("select", "name required disabled multiple size form"),
    ("source", "src type srcset sizes media"),
    ("table", "summary"),
    ("td", "colspan rowspan headers"),
    (
        "textarea",
        "name rows cols placeholder required disabled readonly maxlength form",
    ),
    ("th", "colspan rowspan scope headers"),
    (
        "video",
        "src controls autoplay loop muted poster width height preload playsinline",
    ),
];

pub(super) const PROPERTIES: &str = "align-content align-items align-self animation \
appearance aspect-ratio backdrop-filter background background-color background-image \
background-position background-repeat background-size border border-bottom \
border-collapse border-color border-left border-radius border-right border-style \
border-top border-width bottom box-shadow box-sizing color column-gap columns content \
cursor direction display filter flex flex-basis flex-direction flex-flow flex-grow \
flex-shrink flex-wrap float font font-family font-size font-style font-variant \
font-weight gap grid grid-area grid-column grid-row grid-template \
grid-template-areas grid-template-columns grid-template-rows height inset \
justify-content justify-items justify-self left letter-spacing line-height list-style \
margin margin-bottom margin-inline margin-left margin-right margin-top max-height \
max-width min-height min-width object-fit object-position opacity order outline \
outline-offset overflow overflow-wrap overflow-x overflow-y padding padding-bottom \
padding-inline padding-left padding-right padding-top place-content place-items \
pointer-events position resize right row-gap scroll-behavior table-layout text-align \
text-decoration text-indent text-overflow text-shadow text-transform top transform \
transition translate user-select vertical-align visibility white-space width \
word-break z-index";

/// Whether the text ends inside `{ }`, a quoted value or a comment of markup.
fn inside_code(before: &str) -> bool {
    let mut open = 0usize;
    for c in before.chars() {
        match c {
            '{' => open += 1,
            '}' => open = open.saturating_sub(1),
            _ => {}
        }
    }
    let comment = before
        .rfind("<!--")
        .is_some_and(|at| !before[at..].contains("-->"));
    open > 0 || comment
}

/// The `<style>` or `<script>` element that the text ends in.
fn raw<'a>(before: &str, name: &'a str) -> Option<&'a str> {
    let at = before.rfind(&format!("<{name}"))?;
    (!before[at..].contains(&format!("</{name}"))).then_some(name)
}

/// A place in a rule or a declaration list where a property name starts.
fn property_starts(written: &str) -> bool {
    matches!(written.trim_end().chars().next_back(), Some('{' | ';'))
}

fn words(list: &'static str) -> impl Iterator<Item = &'static str> {
    list.split_ascii_whitespace()
}

/// The names that fit at the end of `before`, the block's text up to the
/// caret, with the kind of each and the length of what is already written.
pub(super) fn names(before: &str) -> Option<(usize, Vec<(&'static str, &'static str)>)> {
    let part = |c: char| c.is_ascii_alphanumeric() || c == '-';
    let head = before.trim_end_matches(part);
    let typed = &before[head.len()..];
    let fits = |list: &'static str, kind: &'static str| {
        words(list)
            .filter(|name| name.starts_with(typed))
            .map(|name| (name, kind))
            .collect::<Vec<_>>()
    };
    let found = if raw(before, "style").is_some() && before.rfind('>') > before.rfind("<style") {
        let body = &before[before.rfind("<style")?..];
        // Inside a rule, not in a selector.
        let in_rule = body.rfind('{') > body.rfind('}');
        (in_rule && property_starts(head)).then(|| fits(PROPERTIES, "property"))?
    } else if raw(before, "script").is_some() && before.rfind('>') > before.rfind("<script") {
        return None;
    } else if let Some(at) = head.rfind('<')
        && at + 1 == head.len()
    {
        if inside_code(head) {
            return None;
        }
        fits(TAGS, "keyword")
    } else {
        let open = head.rfind('<')?;
        let tag = &head[open + 1..];
        if tag.starts_with(['/', '!']) || tag.contains('>') {
            return None;
        }
        // Inside a quoted value only a style has names.
        let quotes = tag.matches('"').count();
        if quotes % 2 == 1 {
            let value = &tag[tag.rfind('"')?..];
            let styled = tag[..tag.rfind('"')?].trim_end().ends_with("style=");
            let starts = value == "\"" || property_starts(value);
            (styled && starts).then(|| fits(PROPERTIES, "property"))?
        } else {
            if inside_code(tag) || !head.ends_with(char::is_whitespace) {
                return None;
            }
            let tag_name = tag.split_ascii_whitespace().next()?;
            let mut names = fits(ATTRIBUTES, "property");
            if let Some((_, list)) = OF_TAG.iter().find(|(name, _)| *name == tag_name) {
                names.splice(0..0, fits(list, "property"));
            }
            names
        }
    };
    (!found.is_empty()).then_some((typed.len(), found))
}

#[cfg(test)]
mod tests {
    use super::names;

    fn first(before: &str) -> Option<&'static str> {
        names(before).map(|(_, found)| found[0].0)
    }

    #[test]
    fn each_place_of_a_block_has_its_own_names() {
        assert_eq!(first("<di"), Some("dialog"));
        assert_eq!(first("<p>a</p>\n<"), Some("a"));
        assert_eq!(first("<a hr"), Some("href"));
        assert_eq!(first("<input typ"), Some("type"));
        assert_eq!(first("<p style=\"col"), Some("color"));
        assert_eq!(first("<style>\n.a { col"), Some("color"));
        assert_eq!(first("<style>\n.a { color: red; wid"), Some("width"));
        // A selector, a value, text, a closing tag and code have no names.
        for none in [
            "<style>\nbo",
            "<style>\n.a { color: re",
            "<p>hel",
            "<p>a</",
            "<a href=\"/x",
            "<p>{a <",
            "<script>\nlet a = 1 <",
            "<!-- <di",
        ] {
            assert_eq!(first(none), None, "{none}");
        }
    }
}
