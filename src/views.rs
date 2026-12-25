//! The one tokenizer for fenced html views. A `view` whose library exports
//! `sealed type Html with [string]` is compiled to code: the compiler
//! concatenates the literal text with escaped values ([`typed`]). A
//! `component` view and a library with `declare` keep the source as data and
//! get its references ([`check`]). Anything that could move the browser into
//! another state is refused for both.
//!
//! | Rule | Why |
//! | --- | --- |
//! | A slot sits in text, `title`/`textarea`, a quoted allowlisted attribute, a URL attribute, or is a whole unquoted boolean or allowlisted attribute (`on=` for a method) | The library knows how to escape there |
//! | No slot after `<`, `</`, `<!` or a part of `</textarea` | A value or a branch could finish a tag |
//! | No text slot or integration point inside `svg` or `math` | Browsers parse them by other rules |
//! | In a typed view, svg attributes take only the slots of [`NUMBERS`], [`PAINTS`], [`REFERENCES`], [`SHAPES`] and the plain allowlist | None of them can hold a URL, a script or an animated attribute's value |
//! | A `style` that holds a slot is a list of declarations made of [`styled`] characters and [`FUNCTIONS`] | One inert token can then never open a URL, a string or another declaration |
//! | A `link href` or `meta content` slot follows a literal `rel`, `name` or `property` from [`PAGES`], [`LOADERS`] or [`Scan::describes`] | What the browser does with the value depends on that word |
//! | A URL that loads code or styles starts with a literal `/`, and each slot in it is one plain name | No value can choose the host or the folder |
//! | A JSON `script` holds one slot and nothing else | The compiler writes the whole body |
//! | No `<` in a raw text, `title` or `textarea` body inside `svg`, `math` or `select` | A browser may read it as markup there |
//! | No `plaintext`, no `template` in `select`, only complete plain tags in `noscript` | Parsers disagree about where they end |
//! | `k:` tags only in element text | Each branch is checked once |
//! | No space before an opening `k:` tag's `>`, and no bare `>` in the text after it | A comparison cannot silently end the tag |
//! | `k:page` is the whole view, and its `head` and `body` are whole and in order | The library writes the document around them |
//! | `k:raw` holds complete markup | Nothing after it can finish it |
//! | A block ends with the `svg`/`math` depth it started with | The same |
//! | Every tag, comment, raw text element and block is closed | The result is safe to put in another view |
//! | No braces in tag names, attribute names, end tags or declarations | A slot there is never filled |

use crate::syntax::{closing_angle, closing_brace};

pub(crate) const MAX_SOURCE: usize = 1 << 20;
const MAX_ATTRIBUTE: usize = 64;
const MAX_REFERENCES: usize = 4096;
const MAX_PATH: usize = 16;
const MAX_EXPRESSION: usize = 1024;
const MAX_NESTING: usize = 32;
const MAX_FOREIGN: usize = 16;

/// Boxed so that the scanner's many error paths stay small in the binary.
type Bad = Box<Rejection>;

/// Whether `name`, which holds no space, is one of the words in `list`.
fn listed(list: &str, name: &str) -> bool {
    list.split(' ').any(|word| word == name)
}

/// Attributes that may hold a slot. Anything else can reach a URL, style,
/// script or navigation sink. Some `data-*` attributes are read as code or as
/// selectors by libraries on the page (htmx, Knockout, Angular, Alpine,
/// Stimulus, Turbo, Bootstrap, Vue scoped styles). A page may use others, so a
/// view author must still not pass untrusted names.
fn allowed(attribute: &str) -> bool {
    listed("class id title alt value placeholder name for lang dir role", attribute)
        || attribute.starts_with("aria-")
        || attribute.strip_prefix("data-").is_some_and(|data| {
            !"hx bind ng x- alpine on action controller turbo bs- target toggle dismiss v- vue ember sveltekit script src href url template"
                .split(' ')
                .any(|prefix| data.starts_with(prefix))
        })
}

fn name_start(c: char) -> bool {
    c.is_ascii_alphabetic() || c == '_'
}

fn name_part(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn blank(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n' | b'\r' | 0x0c)
}

/// The end of the `{name.field}` that starts at `at`, or where its `}` was
/// expected.
fn reference(source: &str, at: usize) -> Result<usize, usize> {
    let mut end = at + 1;
    loop {
        let tail = &source[end..];
        end += tail.find(|c: char| !name_part(c)).unwrap_or(tail.len());
        if source[end..].starts_with('.') && source[end + 1..].starts_with(name_start) {
            end += 1;
            continue;
        }
        break;
    }
    if source[end..].starts_with('}') {
        Ok(end + 1)
    } else {
        Err(end)
    }
}

/// Where a slot sits.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Site {
    /// Element text.
    Text,
    /// `title` and `textarea` in a typed view, which escapes them as attributes.
    Rcdata,
    /// A quoted attribute value, with the attribute name in lower case.
    Attribute(String),
    /// The first slot of a URL (`a href`, `img src`, `form action`), with the
    /// attribute and the literal character after the slot (or nothing). The
    /// library allows only a safe scheme or a relative URL.
    Url(String, String),
    /// Any later slot in such a value, or any slot after a literal path prefix
    /// such as `/books/`. The library percent-encodes it.
    Path(String),
    /// One name in a literal same-origin path that loads a script or a style.
    Asset,
    /// The value of `on=` or `on:submit=`.
    Handler,
    /// An `int` or a `float`. This, [`Site::Asset`] and the next two are in typed
    /// views only.
    Number,
    /// One number, colour or word in a CSS value.
    Css,
    /// The whole body of a JSON script.
    Json,
}

/// One checked `{…}` reference of a view kept as source.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Reference {
    /// The root name: a slot, or a handler at `Site::Handler`.
    pub name: String,
    /// The `.field` accesses after the root, unchecked here.
    pub path: Vec<String>,
    /// Byte span of the whole `{…}` in the file, from `base`.
    pub span: (usize, usize),
    pub site: Site,
}

/// A rejected view: a diagnostic code, a fixed message and a span.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Rejection {
    pub code: &'static str,
    /// Fixed text, or what the KScript parser said about an expression.
    pub message: std::borrow::Cow<'static, str>,
    pub span: (usize, usize),
}

/// Byte offsets into the fence, `from..to`.
pub(crate) type Range = (usize, usize);

/// One part of a checked fence. A `code` range holds the source between the
/// braces (after the keyword), `at` covers the braces.
pub(crate) enum Piece {
    Static(String),
    Slot(Range, Site),
    /// `disabled={done}`: the whole attribute.
    Bool(String, Range),
    /// `title={note}`: omitted when the value is null.
    Nullable(String, Range),
    /// `on={close}` in a component whose library draws no live page: the
    /// action's name.
    Control(Range),
    /// The end of `<button on:click={remove(item.id)}`: the call, whether the
    /// button is disabled, and the words after `on:click.`.
    Press(Range, Option<Given>, String),
    /// The end of a tag with other events, such as `on:keydown.escape={close}`.
    On(Vec<Heard>),
    /// `drag.card={card.id}`: what is dragged, and its value.
    Drag(Option<String>, Range),
    /// `<form on:submit={rename}`, with the inputs that its controls bind,
    /// whether one of them sends files, and the event that saves by itself.
    Open(Range, Vec<String>, bool, String),
    /// The hidden fields of that form, after its start tag.
    Hidden,
    /// `</form>` of that form.
    Close,
    /// The end of the tag of a control with `bind={title}`.
    Field(Box<Field>),
    /// The content of `<textarea bind={notes}>`.
    Area(Range),
    /// `{error(title)}`.
    Problem(Range),
    Block(Directive, Range, Range),
    Else,
    End,
    /// `<head>` in a `k:page`, up to its [`Piece::End`]. The tags themselves
    /// are the library's.
    Head,
    /// The view writes its own `<body>` and `</body>`.
    Body,
}

/// What an attribute beside `bind` holds.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Given {
    Text(String),
    Code(Range),
}

/// A control with `bind={title}`, or an option of such a select.
pub(crate) struct Field {
    /// The input of the action, or the field of the component.
    pub input: Range,
    /// `text`, `secret`, `area`, `flag`, `many`, `one`, `select`, `selects`,
    /// `option`, `file` or `files`.
    pub kind: &'static str,
    /// The value that a tick box of several, a radio button or an option sends.
    pub choice: Option<Given>,
    pub disabled: Option<Given>,
    /// When to send it: the words after `bind.`, each after a space.
    pub words: String,
}

/// One event of an element, and the action that it runs.
#[derive(Clone)]
pub(crate) struct Heard {
    /// The event and its words, such as `keydown.ctrl.k`.
    pub event: String,
    pub call: Range,
    /// The inputs that the event itself fills.
    pub fills: Vec<String>,
    /// What `sort` and `drop` take.
    pub kind: Option<String>,
    /// `on:done.Row.more`: where the component and its action are named.
    pub done: Option<(Range, Range)>,
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Directive {
    If,
    ElseIf,
    For,
    Let,
    Match,
    Case,
    Layout,
    Page,
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    If,
    For,
    Match,
    Page,
}

/// How much of a `k:page` has been read.
#[derive(Clone, Copy, PartialEq)]
enum Document {
    /// The view has no `k:page`.
    Absent,
    Start,
    Head,
    /// After `</head>`.
    Rest,
    Body,
    /// After `</body>`.
    End,
}

struct Block {
    kind: Kind,
    foreign: Vec<String>,
    select: bool,
    submit: Option<Range>,
    otherwise: bool,
    cases: usize,
    at: Range,
}

/// Attributes that take numbers, in a typed view. Written for svg, and safe on
/// any element: the compiler accepts only an `int` or a `float`.
const NUMBERS: &str = "x y x1 y1 x2 y2 cx cy r rx ry fx fy width height viewbox transform offset opacity fill-opacity stroke-opacity stop-opacity stroke-width stroke-dasharray stroke-dashoffset pathlength dur begin";
/// Attributes that hold one colour or `url(#id)`.
const PAINTS: &str = "fill stroke stop-color flood-color lighting-color color";
/// Attributes that hold `url(#id)`.
const REFERENCES: &str = "clip-path mask filter marker-start marker-mid marker-end";
/// Path data inside an svg. A browser ignores what it cannot read as a shape.
const SHAPES: &str = "d path points";
/// The functions beside a slot in `style`. None of them reads a URL.
const FUNCTIONS: &str = "calc clamp max min var rgb rgba hsl hsla rotate scale translate translatex translatey linear-gradient radial-gradient conic-gradient repeating-linear-gradient repeating-radial-gradient repeating-conic-gradient";
/// `rel` words of a `link` whose address is only named or shown as an icon.
const PAGES: &str = "canonical alternate next prev author license help icon shortcut apple-touch-icon apple-touch-icon-precomposed mask-icon";
/// `rel` words of a `link` that loads something the page obeys.
const LOADERS: &str = "stylesheet modulepreload preload manifest prefetch";
/// `name`s of a `meta` that only describe the page. A browser or a library acts
/// on others, such as `referrer`, `viewport` and `htmx-config`.
const DESCRIBES: &str = "description keywords author application-name apple-mobile-web-app-title theme-color color-scheme robots googlebot google-site-verification csrf-token";
/// The last word of a social `property` that holds an address.
const ADDRESSES: &str = "url secure_url image src video audio player stream see_also author publisher song album musician actor director writer series";
/// What the library writes from the value of a `k:page`.
const WRITTEN: &str = "viewport description content-type og:type og:title og:description og:url og:image og:locale og:locale:alternate twitter:card";
/// Scripts a browser keeps as data and never runs.
const DATA: &str = "application/json application/ld+json";

/// Literal characters beside a slot in `style`: no quote, escape, character
/// reference, brace, `@` or `<`.
fn styled(b: u8) -> bool {
    b.is_ascii_alphanumeric() || blank(b) || b"-_.,%#+*/!".contains(&b)
}

/// Attributes that are true by being present.
const BOOLEAN: &str = "allowfullscreen async autofocus autoplay checked controls default defer disabled formnovalidate hidden inert ismap itemscope loop multiple muted nomodule novalidate open playsinline readonly required reversed selected";

/// The text ends part way into markup that a following value or branch could
/// finish.
fn partial(text: &str) -> bool {
    ["<", "</", "<!", "<!-", "<?"]
        .iter()
        .any(|end| text.ends_with(end))
}

fn word(text: &str) -> &str {
    let end = text
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .unwrap_or(text.len());
    &text[..end]
}

/// The fix for a brace that opens with a retired directive word.
fn retired(code: &str) -> Option<&'static str> {
    Some(match word(code) {
        "if" => "Write <k:if condition> and </k:if>, not {if}",
        "else" => "Write <k:else /> or <k:else if condition />, not {else}",
        "end" => "Close a block with </k:if>, </k:for> or </k:match>, not {end}",
        "for" => "Write <k:for item in items> and </k:for>, not {for}",
        "match" => "Write <k:match value> and </k:match>, not {match}",
        "case" => "Write <k:case pattern />, not {case}",
        "let" => "Write <k:let name = value />, not {let}",
        "layout" => "Write <k:layout Name() />, not {layout}",
        _ => return None,
    })
}

/// Whether `<k:` or `</k:`, in any case, starts at `at`.
fn k_tag(source: &str, at: usize) -> bool {
    let tail = &source.as_bytes()[at..];
    let name = match tail {
        [b'<', b'/', rest @ ..] | [b'<', rest @ ..] => rest,
        _ => return false,
    };
    matches!(name, [b'k' | b'K', b':', ..])
}

/// Whether `{` followed by a name, which opens a slot or directive, is at `at`.
pub(crate) fn opens(source: &str, at: usize) -> bool {
    source.as_bytes().get(at) == Some(&b'{')
        && source[at + 1..].chars().next().is_some_and(name_start)
}

fn holds_brace(text: &str) -> bool {
    text.match_indices('{').any(|(i, _)| opens(text, i))
}

/// What a component gives its view beside its fields.
#[derive(Default)]
pub(crate) struct Component<'a> {
    pub name: &'a str,
    pub fields: Vec<&'a str>,
    /// Each action and its declared inputs, and whether one must be given.
    pub actions: Vec<(&'a str, Vec<(&'a str, bool)>)>,
    /// Values the markup reads as `{name()}`.
    pub computed: Vec<&'a str>,
    /// The library that draws live pages, the words it knows after `bind.` and
    /// the events that it knows after `on:`.
    pub live: Option<(&'a str, &'a str, &'a str)>,
}

impl Component<'_> {
    pub(crate) fn action(&self, name: &str) -> Option<&[(&'_ str, bool)]> {
        let found = self.actions.iter().find(|(action, _)| *action == name)?;
        Some(&found.1)
    }
}

/// `<form on:submit={…}>` up to its end tag.
#[derive(Clone, Copy, Default)]
struct Form {
    /// Open blocks when it started.
    depth: usize,
    /// How much of `bound` came before it.
    bound: usize,
    /// Its [`Piece::Open`].
    piece: usize,
}

/// A control that was bound: its input, whether it is one of several choices,
/// and whether it is always drawn.
struct Bound(Range, bool, bool);

/// What the literal attributes of a `link`, `meta` or `script` say its address
/// or content is. A later attribute only ever makes it stricter.
#[derive(Clone, Copy, Default, PartialEq, PartialOrd)]
enum Sink {
    /// Nothing says so yet, so it takes no slot.
    #[default]
    Unknown,
    Text,
    /// A checked URL.
    Page,
    /// A same-origin file.
    Asset,
    Refused,
}

/// The attributes of a control that say how its value is sent.
#[derive(Default)]
struct Sent {
    press: Option<Range>,
    /// The words after `on:click.`.
    presses: String,
    heard: Vec<Heard>,
    drag: Option<(Option<String>, Range)>,
    bind: Option<Range>,
    words: String,
    name: Option<Range>,
    kind: Option<Range>,
    value: Option<Range>,
    disabled: Option<Range>,
    multiple: Option<Range>,
    /// `form`, `checked` or `selected`, which `bind` writes.
    odd: Option<Range>,
}

struct Scan<'a> {
    source: &'a str,
    base: usize,
    /// A typed view takes expressions and directives. Otherwise a slot is a
    /// name with fields, and `on=` takes one of `handlers`.
    typed: bool,
    /// `None` in a plain view.
    component: Option<&'a Component<'a>>,
    /// Parameters and every `let` and `for` name, which a script or style body
    /// must not seem to fill.
    names: Vec<String>,
    pieces: Vec<Piece>,
    /// Start of the literal text not yet pushed.
    from: usize,
    count: usize,
    /// Open `<svg>` and `<math>` elements. A depth, not a flag: a nested
    /// element's end tag must not end the outer one.
    foreign: Vec<String>,
    /// Inside `<select>`, where older parsers ignore most start tags.
    select: bool,
    /// The action of the open `<form on:submit={…}>`.
    submit: Option<Range>,
    /// Inside any form.
    form: bool,
    open: Form,
    /// The body of a `k:raw`, which is copied as written.
    raw: bool,
    bound: Vec<Bound>,
    /// The input of the open `<select bind={…}>`, and of a `<textarea>` whose
    /// tag has just been read.
    chosen: Option<Range>,
    area: Option<Range>,
    sent: Sent,
    /// Whether the first `type` of the tag being read is one of [`DATA`].
    data: Option<bool>,
    /// Of the tag being read, and whether a slot already relied on it.
    sink: Sink,
    relied: bool,
    /// The one thing that this component drags without a name for it.
    dragged: bool,
    page: Document,
    /// Only blank text and comments may stand between here and the next
    /// `<head>`, `<body>` or `</k:page>` of the page.
    page_from: usize,
    blocks: Vec<Block>,
}

impl<'a> Scan<'a> {
    #[inline(never)]
    fn reject(&self, message: &'static str, from: usize, to: usize) -> Bad {
        Box::new(Rejection {
            code: "KS_VIEW",
            message: message.into(),
            span: (self.base + from, self.base + to.max(from)),
        })
    }

    /// The offset of the `}` closing the brace at `at`.
    #[inline(never)]
    fn close(&self, at: usize) -> Result<usize, Bad> {
        if !self.typed {
            return match reference(self.source, at) {
                Ok(end) => Ok(end - 1),
                Err(end) => Err(self.reject("Expected } to close this reference", at, end)),
            };
        }
        // The limit also bounds the work an unclosed brace can cost.
        let mut limit = self.source.len().min(at + MAX_EXPRESSION + 2);
        while !self.source.is_char_boundary(limit) {
            limit -= 1;
        }
        closing_brace(&self.source[..limit], at + 1).ok_or_else(|| {
            self.reject(
                "Expected } to close this expression within 1 KiB",
                at,
                at + 1,
            )
        })
    }

    /// Literal text up to `to`, with `\{` read as `{`.
    fn flush(&mut self, to: usize) {
        if to > self.from {
            let text = self.source[self.from..to].replace("\\{", "{");
            self.pieces.push(Piece::Static(text));
            self.from = to;
        }
    }

    #[inline(never)]
    fn push(&mut self, piece: Piece, at: usize, end: usize) -> Result<(), Bad> {
        self.count += 1;
        if self.count > MAX_REFERENCES {
            return Err(self.reject("The view has too many references", at, end));
        }
        self.pieces.push(piece);
        self.from = end;
        Ok(())
    }

    /// Check the `{name.field}` at `at` against the declared names.
    fn name(&self, at: usize, close: usize, site: &Site) -> Result<(), Bad> {
        let end = close + 1;
        let mut parts = self.source[at + 1..close].split('.');
        let root = parts.next().unwrap_or_default();
        let fields = parts.count();
        if fields >= MAX_PATH {
            return Err(self.reject("A reference path is too long", at, end));
        }
        let slot = self.names.iter().any(|n| n == root);
        let handler = self.acts(root);
        let message = match site {
            Site::Handler if fields == 0 && handler => return Ok(()),
            Site::Handler if fields > 0 || slot => "on= takes a declared method",
            Site::Handler => return Err(self.unknown("Unknown method", at, end)),
            _ if slot => return Ok(()),
            _ if handler => "A method belongs in on=",
            _ => return Err(self.unknown("Unknown name", at, end)),
        };
        Err(self.reject(message, at, end))
    }

    /// `{remove}` or `{remove(item.id)}`, whose brace is at `at`.
    fn call(&self, at: usize, close: usize) -> Result<(), Bad> {
        let code = &self.source[at + 1..close];
        let name = word(code);
        let rest = &code[name.len()..];
        // `draw` changes nothing but the fields that inputs bind.
        if !(self.acts(name) || name == "draw") {
            let mut rejection = self.unknown("The component has no such action", at, close + 1);
            let actions = self.component().into_iter().flat_map(|c| &c.actions);
            let names: Vec<&str> = actions.map(|(name, _)| *name).collect();
            if !names.is_empty() {
                let names = names.join(", ");
                rejection.message = format!("No such action. The component has {names}").into();
            }
            return Err(rejection);
        }
        if rest.is_empty() || rest.starts_with('(') && rest.ends_with(')') {
            return Ok(());
        }
        Err(self.reject(
            "Write an action, as in {add} or {remove(item.id)}",
            at,
            close + 1,
        ))
    }

    /// The component of this markup.
    fn component(&self) -> Option<&'a Component<'a>> {
        self.component.filter(|_| crate::view_html::HOST)
    }

    /// Whether the component declares this action.
    fn acts(&self, name: &str) -> bool {
        self.component().is_some_and(|c| c.action(name).is_some())
    }

    /// The library that draws live pages, in a typed view.
    fn live(&self) -> Option<&str> {
        let live = self.component().filter(|_| self.typed && !self.raw)?.live?;
        Some(live.1)
    }

    /// The events that this library knows.
    fn triggers(&self) -> &'a str {
        let live = self.component().and_then(|component| component.live);
        live.map_or("", |live| live.2)
    }

    /// Whether this attribute is an event or a drag of a live component.
    fn acting(&self, attribute: &str) -> bool {
        self.live().is_some()
            && (attribute.starts_with("on:") && !listed("on:click on:submit", attribute)
                || attribute == "drag"
                || attribute.starts_with("drag."))
    }

    /// An attribute beside `bind`: one text, or one slot.
    fn given(&self, (from, to): Range) -> Result<Given, Bad> {
        let text = &self.source[from..to];
        if opens(self.source, from) && self.close(from)? + 1 == to {
            return Ok(Given::Code((from + 1, to - 1)));
        }
        if holds_brace(text) || text.contains('&') {
            return Err(self.reject("Write this value as one text or one {value}", from, to));
        }
        Ok(Given::Text(text.replace("\\{", "{")))
    }

    fn flagged(&self, flag: Option<Range>) -> Result<Option<Given>, Bad> {
        flag.map(|at| match opens(self.source, at.0) {
            true => self.given(at),
            false => Ok(Given::Text(String::new())),
        })
        .transpose()
    }

    /// The end of a start tag, whose last attribute ends at `at`.
    fn control(&mut self, tag: &str, at: usize) -> Result<(), Bad> {
        let sent = std::mem::take(&mut self.sent);
        if self.component().is_none() {
            return Ok(());
        }
        let source = self.source;
        let disabled = self.flagged(sent.disabled)?;
        if let Some(call) = sent.press {
            self.flush(at);
            self.push(Piece::Press(call, disabled.clone(), sent.presses), at, at)?;
        }
        if let Some((kind, code)) = sent.drag {
            self.flush(at);
            self.push(Piece::Drag(kind, code), at, at)?;
        }
        if !sent.heard.is_empty() {
            self.flush(at);
            self.push(Piece::On(sent.heard), at, at)?;
        }
        if tag == "option"
            && let Some(input) = self.chosen
        {
            let Some(value) = sent.value else {
                return Err(self.reject("Give each option of a bound select a value", at, at));
            };
            if let Some((from, to)) = sent.odd {
                return Err(self.reject("bind on the select writes this", from, to));
            }
            let choice = Some(self.given(value)?);
            return self.field(input, "option", choice, disabled, String::new(), at);
        }
        let Some(bind) = sent.bind else {
            if !sent.words.is_empty() {
                return Err(self.reject("This word follows a bind={name}", at, at));
            }
            // What the form sends is what its controls bind.
            if self.submit.is_some()
                && listed("input textarea select button", tag)
                && let Some((from, to)) = sent.name
                && self.component().is_some_and(|c| c.live.is_some())
            {
                return Err(self.reject("Write bind={name} here, not name", from, to));
            }
            return Ok(());
        };
        if let Some((from, to)) = sent.name {
            return Err(self.reject("bind writes the name", from, to));
        }
        if let Some((from, to)) = sent.odd {
            return Err(self.reject("bind writes this", from, to));
        }
        let several = sent.multiple.is_some();
        if let Some((from, to)) = sent.multiple.filter(|m| opens(source, m.0)) {
            return Err(self.reject("Write multiple without a value here", from, to));
        }
        let typed = sent.kind.map_or("text", |(a, b)| &source[a..b]);
        let kind = match (tag, &*typed.to_ascii_lowercase()) {
            ("textarea", _) => "area",
            ("select", _) if several => "selects",
            ("select", _) => "select",
            (_, "checkbox") if sent.value.is_some() => "many",
            (_, "checkbox") => "flag",
            (_, "radio") if sent.value.is_some() => "one",
            (_, "radio") => {
                return Err(self.reject("Give each radio button a value", bind.0, bind.1));
            }
            (_, "file") if self.submit.is_none() => {
                return Err(self.reject(
                    "A file is sent by a form: put this in a <form on:submit={name}>",
                    bind.0,
                    bind.1,
                ));
            }
            (_, "file") if several => "files",
            (_, "file") => "file",
            (_, "password") => "secret",
            (_, kind)
                if listed(
                    "color date datetime-local email hidden month number range search tel text time url week",
                    kind,
                ) =>
            {
                "text"
            }
            _ => {
                let (from, to) = sent.kind.unwrap_or(bind);
                return Err(self.reject("bind needs an input that sends a value", from, to));
            }
        };
        let choice = matches!(kind, "many" | "one");
        if let Some((from, to)) = sent.value
            && !choice
        {
            return Err(self.reject(
                "bind writes the value. Give the component a field of this name to start with one",
                from,
                to,
            ));
        }
        if matches!(kind, "secret" | "file" | "files")
            && sent
                .words
                .split(' ')
                .any(|w| w != "change" && w != "blur" && !w.is_empty())
        {
            return Err(self.reject("This input is sent with its form alone", bind.0, bind.1));
        }
        // Inside a block it can be left out or drawn again.
        let always = self.blocks.len()
            == if self.submit.is_some() {
                self.open.depth
            } else {
                0
            };
        let first = if self.submit.is_some() {
            self.open.bound
        } else {
            0
        };
        let name = &source[bind.0..bind.1];
        if self.bound[first..]
            .iter()
            .any(|b| &source[b.0.0..b.0.1] == name && (b.1 != choice || !choice && b.2 && always))
        {
            return Err(self.reject("This input is already bound", bind.0 - 1, bind.1 + 1));
        }
        self.bound.push(Bound(bind, choice, always));
        if (kind == "file" || kind == "files")
            && let Some(Piece::Open(_, _, files, _)) = self.pieces.get_mut(self.open.piece)
        {
            *files = true;
        }
        match tag {
            "select" => self.chosen = Some(bind),
            "textarea" => self.area = Some(bind),
            _ => {}
        }
        let choice = sent.value.map(|value| self.given(value)).transpose()?;
        self.field(bind, kind, choice, disabled, sent.words, at)
    }

    fn field(
        &mut self,
        input: Range,
        kind: &'static str,
        choice: Option<Given>,
        disabled: Option<Given>,
        words: String,
        at: usize,
    ) -> Result<(), Bad> {
        self.flush(at);
        let field = Field {
            input,
            kind,
            choice,
            disabled,
            words,
        };
        self.push(Piece::Field(Box::new(field)), at, at)
    }

    /// Whether the open form's action, or else the component, has this input.
    fn declares(&self, from: usize, to: usize) -> Result<(), Bad> {
        let input = &self.source[from..to];
        let component = self.component().into_iter();
        let (what, names): (_, Vec<&str>) = match self.submit {
            Some((from, to)) => {
                let action = word(&self.source[from..to]);
                let inputs = component.filter_map(|c| c.action(action)).flatten();
                (
                    "The action has no such input",
                    inputs.map(|(name, _)| *name).collect(),
                )
            }
            None => {
                let fields = component.flat_map(|c| &c.fields);
                ("The component has no such field", fields.copied().collect())
            }
        };
        if names.contains(&input) {
            return Ok(());
        }
        let mut rejection = self.unknown(what, from - 1, to + 1);
        if !names.is_empty() {
            rejection.message = format!("{what}. It has {}", names.join(", ")).into();
        }
        Err(rejection)
    }

    /// The words of `bind.live.address`.
    fn words(&mut self, attribute: &str, from: usize, to: usize) -> Result<(), Bad> {
        let known = self.live().unwrap_or_default().to_owned();
        for word in attribute.split('.').skip(1) {
            let digits = word.bytes().take_while(u8::is_ascii_digit).count();
            let wait = (1..=5).contains(&digits) && matches!(&word[digits..], "ms" | "s");
            if !wait && !known.split(' ').any(|k| k == word && !k.is_empty()) {
                let mut rejection = self.reject("Unknown word after bind", from, to);
                rejection.message = format!(
                    "Unknown word after bind. Use {} or a wait such as 500ms",
                    known.replace(' ', ", ")
                )
                .into();
                return Err(rejection);
            }
            self.sent.words.push(' ');
            self.sent.words.push_str(word);
        }
        Ok(())
    }

    /// `on:keydown.escape={close}` or `drag.card={card.id}`, whose brace is at
    /// `at`. The library names the events and says what may follow each.
    fn heard(&mut self, tag: &str, name: usize, at: usize, close: usize) -> Result<usize, Bad> {
        let source = self.source;
        let end = close + 1;
        let written = source[name..at].trim_end_matches(|c: char| c == '=' || c.is_whitespace());
        if self.select || !self.foreign.is_empty() {
            return Err(self.reject("An event cannot be inside a select, svg or math", name, end));
        }
        let code = (at + 1, close);
        let plain = |word: &str| {
            word.starts_with(|c: char| c.is_ascii_lowercase())
                && word.len() <= 32
                && word.bytes().all(|b| b.is_ascii_alphanumeric())
        };
        let mut words = written.split('.');
        let first = words.next().unwrap_or_default();
        if first.eq_ignore_ascii_case("drag") {
            let kind = words.next().map(str::to_owned);
            if words.next().is_some() || kind.as_deref().is_some_and(|kind| !plain(kind)) {
                return Err(self.reject("Write drag.card={card.id}", name, end));
            }
            if self.sent.drag.is_some() {
                return Err(self.reject("This element is dragged already", name, end));
            }
            if kind.is_none() && std::mem::replace(&mut self.dragged, true) {
                return Err(self.reject(
                    "This component drags two things. Name each, as in drag.card={card.id}",
                    name,
                    end,
                ));
            }
            self.flush(name);
            self.from = end;
            self.sent.drag = Some((kind, code));
            return Ok(end);
        }
        self.call(at, close)?;
        let event = first.get(3..).unwrap_or_default().to_ascii_lowercase();
        let mut heard = Heard {
            event: event.clone(),
            call: code,
            fills: vec![],
            kind: None,
            done: None,
        };
        if event == "done" {
            // `on:done.Row.more` or `on:done.parts.Row.more`, and `.page`.
            let from = name + first.len() + 1;
            let named = written.get(first.len() + 1..).unwrap_or_default();
            let (named, page) = match named.strip_suffix(".page") {
                Some(named) => (named, true),
                None => (named, false),
            };
            let Some((component, action)) = named.rsplit_once('.').filter(|(component, action)| {
                let last = component.rsplit('.').next().unwrap_or_default();
                last.starts_with(|c: char| c.is_ascii_uppercase()) && plain(action)
            }) else {
                return Err(self.reject(
                    "Name the component and its action, as in on:done.Row.remove={changed}",
                    name,
                    end,
                ));
            };
            let to = from + component.len();
            heard.done = Some(((from, to), (to + 1, to + 1 + action.len())));
            if page {
                heard.event = "done.page".into();
            }
        } else {
            let known = self.triggers();
            let of = |entry: &str| entry.split('(').next() == Some(event.as_str());
            let Some(entry) = known.split(' ').find(|entry| of(entry)) else {
                let names = known.split(' ').filter_map(|entry| entry.split('(').next());
                let names: Vec<&str> = names.filter(|name| !name.is_empty()).collect();
                let mut rejection = self.reject("", name, end);
                rejection.message = format!(
                    "Unknown event. Use {} or done.Component.action",
                    names.join(", ")
                )
                .into();
                return Err(rejection);
            };
            let (fills, takes) = entry[event.len() + 1..]
                .split_once("):")
                .unwrap_or_default();
            let takes: Vec<&str> = takes.split(',').filter(|word| !word.is_empty()).collect();
            let fills = fills.split(',').filter(|name| !name.is_empty());
            heard.fills = fills.map(str::to_owned).collect();
            let mut limited = false;
            let mut every = false;
            for word in words {
                let digits = word.bytes().take_while(u8::is_ascii_digit).count();
                let time = match &word[digits..] {
                    "ms" => word[..digits].parse::<u32>().ok(),
                    "s" => word[..digits]
                        .parse::<u32>()
                        .ok()
                        .map(|n| n.saturating_mul(1000)),
                    _ => None,
                };
                let time = time.filter(|_| (1..=5).contains(&digits));
                let allowed = match time {
                    Some(time) if takes.contains(&"every1000") => {
                        every = true;
                        time >= 1000
                    }
                    Some(_) => std::mem::take(&mut limited) || takes.contains(&"wait"),
                    None if limited => false,
                    None if takes.contains(&"kind") => {
                        plain(word) && heard.kind.replace(word.to_owned()).is_none()
                    }
                    None => {
                        limited = word == "limit";
                        takes.contains(&word) && word != "wait" && word != "every1000"
                    }
                };
                if !allowed {
                    return Err(self.word(&event, &takes, name, at));
                }
                if heard.kind.is_none() {
                    heard.event.push('.');
                    heard.event.push_str(word);
                }
            }
            if limited || takes.contains(&"every1000") && !every {
                return Err(self.word(&event, &takes, name, at));
            }
        }
        if event == "click" {
            if tag != "button" {
                return Err(self.reject("Only a button takes on:click", name, end));
            }
            if self.sent.press.is_some() {
                return Err(self.reject("A button has one action", name, end));
            }
            self.sent.press = Some(code);
            self.sent.presses = heard.event.split_once('.').map_or("", |e| e.1).to_owned();
        } else if tag == "form" {
            // A form saves itself with the action that it submits.
            let same = self
                .submit
                .is_some_and(|(from, to)| source[from..to] == source[code.0..code.1]);
            if !same || !matches!(event.as_str(), "input" | "change") {
                return Err(self.reject(
                    "A form takes on:submit={save}, and on:input.1s={save} or on:change={save} beside it to save by itself",
                    name,
                    end,
                ));
            }
            if let Some(Piece::Open(.., saves)) = self.pieces.get_mut(self.open.piece) {
                *saves = heard.event;
            }
        } else {
            if self
                .sent
                .heard
                .iter()
                .any(|h| h.event == heard.event && h.done.is_none() && h.kind == heard.kind)
            {
                return Err(self.reject("This element has that event already", name, end));
            }
            self.sent.heard.push(heard);
        }
        self.flush(name);
        self.from = end;
        Ok(end)
    }

    /// What may follow `on:keydown.`.
    fn word(&self, event: &str, takes: &[&str], from: usize, to: usize) -> Bad {
        let mut words: Vec<&str> = takes
            .iter()
            .map(|word| match *word {
                "wait" => "a wait such as 300ms",
                "limit" => "limit.1s",
                "every1000" => "a time of at least 1s, as in on:every.5s",
                "kind" => "one name for what is dragged",
                word => word,
            })
            .filter(|word| word.len() > 1)
            .collect();
        if takes.contains(&"k") {
            words.push("a letter or digit");
        }
        let mut rejection = self.reject("", from, to);
        rejection.message = match words.is_empty() {
            true => format!("Nothing follows on:{event}"),
            false => format!("After on:{event} write {}", words.join(", ")),
        }
        .into();
        rejection
    }

    /// `bind={title}`, whose brace is at `at`. The library writes what it needs
    /// at the end of the tag.
    fn bind(
        &mut self,
        tag: &str,
        attribute: &str,
        name: usize,
        at: usize,
        close: usize,
    ) -> Result<usize, Bad> {
        let end = close + 1;
        if self.live().is_none() {
            return Err(self.reject(
                "bind needs a component library that draws live pages",
                name,
                end,
            ));
        }
        if !listed("input textarea select", tag) {
            return Err(self.reject("Only input, textarea and select take bind=", name, end));
        }
        if self.select || !self.foreign.is_empty() {
            return Err(self.reject("bind cannot be inside a select, svg or math", name, end));
        }
        self.declares(at + 1, close)?;
        if self.sent.bind.is_some() {
            return Err(self.reject("This input is already bound", at, end));
        }
        self.words(attribute, name, at)?;
        self.flush(name);
        self.from = end;
        self.sent.bind = Some((at + 1, close));
        Ok(end)
    }

    /// The end of `<form on:submit={…}>`.
    fn complete(&mut self) {
        let source = self.source;
        let inputs = self.bound.drain(self.open.bound..);
        let names = inputs.map(|b| source[b.0.0..b.0.1].to_owned()).collect();
        if let Some(Piece::Open(_, bound, ..)) = self.pieces.get_mut(self.open.piece) {
            *bound = names;
        }
    }

    /// `{error(title)}` at `at`, unless the component computes its own.
    fn problem(&mut self, at: usize) -> Result<Option<usize>, Bad> {
        if self.live().is_none() || self.names.iter().any(|n| n == "error") {
            return Ok(None);
        }
        let close = self.close(at)?;
        let code = &self.source[at + 1..close];
        let Some(name) = code
            .strip_prefix("error(")
            .and_then(|c| c.strip_suffix(')'))
        else {
            return Ok(None);
        };
        let from = at + 1 + "error(".len();
        self.declares(from, from + name.len())?;
        if !self.foreign.is_empty() {
            return Err(self.reject("A slot cannot appear inside svg or math", at, close + 1));
        }
        self.flush(at);
        self.push(Piece::Problem((from, from + name.len())), at, close + 1)?;
        Ok(Some(close + 1))
    }

    fn unknown(&self, message: &'static str, from: usize, to: usize) -> Bad {
        let mut rejection = self.reject(message, from, to);
        rejection.code = "KS_NAME";
        rejection
    }

    fn slot(&mut self, at: usize, context: Site) -> Result<usize, Bad> {
        let close = self.close(at)?;
        let end = close + 1;
        if self.typed
            && let Some(fix) = retired(&self.source[at + 1..close])
        {
            return Err(self.reject(fix, at, end));
        }
        if partial(&self.source[..at]) {
            return Err(self.reject("A slot cannot follow <", at, end));
        }
        // An attribute is read the same way in svg. What svg follows as a URL
        // is still refused.
        let attribute = match &context {
            Site::Attribute(_) | Site::Number | Site::Css => true,
            Site::Path(name) => !listed("href src action", name),
            _ => false,
        };
        if !(self.foreign.is_empty() || attribute && self.vector()) {
            return Err(self.reject("A slot cannot appear inside svg or math", at, end));
        }
        if !self.typed {
            self.name(at, close, &context)?;
        }
        self.flush(at);
        self.push(Piece::Slot((at + 1, close), context), at, end)?;
        Ok(end)
    }

    /// What `attribute="value"` of `tag` says about its address or content.
    fn describes(tag: &str, attribute: &str, value: &str) -> Sink {
        let value = value.to_ascii_lowercase();
        let words = || value.split_ascii_whitespace();
        match (tag, attribute) {
            ("link", "rel") if words().any(|w| listed(LOADERS, w)) => Sink::Asset,
            ("link", "rel") if words().next().is_some() && words().all(|w| listed(PAGES, w)) => {
                Sink::Page
            }
            ("meta", "name" | "property") => {
                let mut parts = value.split(':');
                let social = parts.next().is_some_and(|root| {
                    listed(
                        "og twitter article book profile product music video fb",
                        root,
                    )
                });
                let last = parts.next_back();
                if listed(DESCRIBES, &value) {
                    Sink::Text
                } else if !social
                    || last.is_none()
                    || value.contains(":app:url:")
                    || !value
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"-_:".contains(&b))
                {
                    Sink::Refused
                } else if last.is_some_and(|last| listed(ADDRESSES, last)) {
                    Sink::Page
                } else {
                    Sink::Text
                }
            }
            ("link", "rel") | ("meta", "http-equiv") => Sink::Refused,
            _ => Sink::Unknown,
        }
    }

    /// Inside `svg` alone, in a typed view.
    fn vector(&self) -> bool {
        self.typed && !self.foreign.is_empty() && self.foreign.iter().all(|name| name == "svg")
    }

    /// A slot in element text.
    fn unit(&mut self, at: usize) -> Result<usize, Bad> {
        self.head_text(at, at + 1)?;
        if !self.select
            && let Some(end) = self.problem(at)?
        {
            return Ok(end);
        }
        // Markup built elsewhere could hold what a select refuses, so here a
        // slot is escaped and `Html` is a type error.
        let site = if self.select {
            Site::Rcdata
        } else {
            Site::Text
        };
        self.slot(at, site)
    }

    /// A `<k:…>` or `</k:…>` tag in element text.
    fn directive(&mut self, at: usize) -> Result<usize, Bad> {
        let source = self.source;
        let closing = source[at + 1..].starts_with('/');
        let start = at + if closing { 4 } else { 3 };
        if !self.typed {
            return Err(self.reject("k: tags need a view that returns Html", at, start));
        }
        if !source[at..start].ends_with("k:") {
            return Err(self.reject("Write k: tags in lower case", at, start));
        }
        let name = word(&source[start..]);
        let after = start + name.len();
        let mut limit = source.len().min(after + MAX_EXPRESSION + 2);
        while !source.is_char_boundary(limit) {
            limit -= 1;
        }
        let Some(angle) = closing_angle(&source[..limit], after) else {
            return Err(self.reject("Expected > to close this k: tag within 1 KiB", at, after));
        };
        let end = angle + 1;
        let span = (at, end);
        if partial(&source[..at]) {
            return Err(self.reject("A k: tag cannot follow <", at, end));
        }
        self.flush(at);
        if closing {
            if !source[after..angle].trim().is_empty() {
                return Err(self.reject("A closing k: tag holds only its name", at, end));
            }
            let kind = match name {
                "if" => Kind::If,
                "for" => Kind::For,
                "match" => Kind::Match,
                "page" => Kind::Page,
                _ => return Err(self.reject("This k: tag is not closed", at, end)),
            };
            let Some(index) = self.innermost(kind) else {
                return Err(self.reject("This tag does not close the open block", at, end));
            };
            if self.blocks[index].kind == Kind::Match && self.blocks[index].cases == 0 {
                return Err(self.reject("k:match needs a k:case", at, end));
            }
            self.balanced(index, span)?;
            if kind == Kind::Page {
                match self.page {
                    Document::Start | Document::Rest => {}
                    Document::End if source[self.page_from..at].trim().is_empty() => {}
                    Document::End => {
                        return Err(self.reject("Nothing follows </body>", self.page_from, at));
                    }
                    _ => return Err(self.reject("Close head and body before this", at, end)),
                }
                if !source[end..].trim().is_empty() {
                    return Err(self.reject("k:page is the whole view", at, end));
                }
            }
            self.blocks.pop();
            self.push(Piece::End, at, end)?;
            return Ok(end);
        }
        let single = listed("else case let layout", name);
        let closed = source[..angle].ends_with('/');
        let to = if closed { angle - 1 } else { angle };
        let code = &source[after..to];
        let rest = code.trim();
        if !closed && code.ends_with(|c: char| c.is_ascii_whitespace()) {
            return Err(self.reject(
                "No space before > in a k: tag. Put a comparison in brackets",
                at,
                end,
            ));
        }
        if closed != single {
            let message = if single {
                "End this k: tag with />"
            } else {
                "This k: tag has a body, so it does not end with />"
            };
            return Err(self.reject(message, at, end));
        }
        if name == "raw" {
            if !rest.is_empty() {
                return Err(self.reject("k:raw takes nothing", at, end));
            }
            return self.literal(at, end);
        }
        if let Some(found) = self.bare_angle(end) {
            return Err(self.reject(
                "Write &gt; here, or put a comparison in the k: tag in brackets",
                at,
                found + 1,
            ));
        }
        let piece = match name {
            "if" => {
                self.open(Kind::If, span)?;
                Piece::Block(Directive::If, (after, to), span)
            }
            "for" => {
                self.open(Kind::For, span)?;
                let (first, tail) = (word(rest), rest[word(rest).len()..].trim_start());
                self.names.push(first.to_owned());
                if let Some(tail) = tail.strip_prefix(',') {
                    self.names.push(word(tail.trim_start()).to_owned());
                }
                // `for x in xs`, keyword included.
                Piece::Block(Directive::For, (start, to), span)
            }
            "match" => {
                self.open(Kind::Match, span)?;
                Piece::Block(Directive::Match, (after, to), span)
            }
            "case" => {
                let Some(index) = self.innermost(Kind::Match) else {
                    return Err(self.reject("k:case belongs in k:match", at, end));
                };
                self.balanced(index, span)?;
                if self.blocks[index].otherwise {
                    return Err(self.reject("k:case cannot follow k:else", at, end));
                }
                self.blocks[index].cases += 1;
                if self.blocks[index].cases == 1 {
                    // Only blank text sits between `k:match` and its first case.
                    let from = self.blocks[index].at.1;
                    if !source[from..at].trim().is_empty() {
                        return Err(self.reject("Expected k:case after k:match", from, at));
                    }
                    if matches!(self.pieces.last(), Some(Piece::Static(_))) {
                        self.pieces.pop();
                    }
                }
                Piece::Block(Directive::Case, (after, to), span)
            }
            "let" => {
                self.names.push(word(rest).to_owned());
                Piece::Block(Directive::Let, (start, to), span)
            }
            "else" => {
                let chained = word(rest) == "if";
                let Some(index) = self.blocks.len().checked_sub(1).filter(|&i| {
                    let block = &self.blocks[i];
                    !block.otherwise
                        && match block.kind {
                            Kind::If => rest.is_empty() || chained,
                            Kind::Match => rest.is_empty() && block.cases > 0,
                            Kind::For | Kind::Page => false,
                        }
                }) else {
                    return Err(self.reject("k:else does not belong here", at, end));
                };
                self.balanced(index, span)?;
                if chained {
                    let from = after + code.find("if").unwrap_or(0) + 2;
                    Piece::Block(Directive::ElseIf, (from, to), span)
                } else {
                    self.blocks[index].otherwise = true;
                    Piece::Else
                }
            }
            "page" => {
                if self.component().is_some() {
                    return Err(self.reject("A component is part of a page", at, end));
                }
                if self.count != 0 || !source[..at].trim().is_empty() {
                    return Err(self.reject("k:page is the whole view", at, end));
                }
                self.open(Kind::Page, span)?;
                self.page = Document::Start;
                self.page_from = end;
                Piece::Block(Directive::Page, (after, to), span)
            }
            "layout" => {
                if self.count != 0 || !source[..at].trim().is_empty() {
                    return Err(self.reject("k:layout opens the view", at, end));
                }
                Piece::Block(Directive::Layout, (after, to), span)
            }
            _ => return Err(self.reject("Unknown k: tag", at, end)),
        };
        self.push(piece, at, end)?;
        Ok(end)
    }

    /// A `>` in the literal text after a tag, before the next tag. It would
    /// follow a tag that an unbracketed comparison closed early.
    fn bare_angle(&self, mut at: usize) -> Option<usize> {
        let source = self.source;
        while let Some(c) = source[at..].chars().next() {
            match c {
                '>' => return Some(at),
                '<' if source[at + 1..]
                    .starts_with(|c: char| c.is_ascii_alphabetic() || c == '/' || c == '!') =>
                {
                    break;
                }
                '{' if opens(source, at) => at = self.close(at).ok()? + 1,
                // A string of the comparison may hold `<`.
                '"' => {
                    let end = source[at + 1..].find(['"', '\n']);
                    let closed = end.filter(|&n| source.as_bytes()[at + 1 + n] == b'"');
                    at += closed.map_or(1, |n| n + 2);
                }
                _ => at += c.len_utf8(),
            }
        }
        None
    }

    /// `<k:raw>`, whose tag spans `at..from`: the body is copied as written.
    /// It is checked as markup with its braces masked, so it opens nothing that
    /// a following slot could be part of.
    fn literal(&mut self, at: usize, from: usize) -> Result<usize, Bad> {
        let source = self.source;
        let Some(len) = source[from..].find("</k:raw>") else {
            return Err(self.reject("k:raw is not closed", at, from));
        };
        let to = from + len;
        self.count += 1;
        if self.count > MAX_REFERENCES {
            return Err(self.reject("The view has too many references", at, from));
        }
        // Only the body is copied, so many bodies stay linear.
        let masked = source[from..to].replace('{', "_");
        let mut body = Scan {
            source: &masked,
            base: self.base + from,
            typed: true,
            component: self.component,
            names: vec![],
            pieces: vec![],
            from: 0,
            count: 0,
            foreign: self.foreign.clone(),
            select: self.select,
            submit: self.submit,
            form: self.form,
            // Its inputs are its own, and it closes no form around it.
            open: Form::default(),
            raw: true,
            bound: vec![],
            chosen: None,
            area: None,
            sent: Sent::default(),
            data: None,
            sink: Sink::Unknown,
            relied: false,
            dragged: false,
            page: self.page,
            page_from: 0,
            blocks: vec![],
        };
        let mut next = 0;
        while let Some(found) = masked[next..].find('<') {
            body.head_text(next, next + found)?;
            next = body.element(next + found)?;
        }
        body.head_text(next, masked.len())?;
        if body.foreign != self.foreign
            || body.select != self.select
            || body.submit != self.submit
            || partial(&masked)
        {
            return Err(self.reject("k:raw holds complete markup", at, to));
        }
        self.form = body.form;
        // The empty text on each side takes the trimming of the outer text.
        for text in ["", &source[from..to], ""] {
            self.pieces.push(Piece::Static(text.to_owned()));
        }
        let end = to + "</k:raw>".len();
        self.from = end;
        Ok(end)
    }

    fn open(&mut self, kind: Kind, at: Range) -> Result<(), Bad> {
        if self.blocks.len() >= MAX_NESTING {
            return Err(self.reject("Blocks nest too deeply", at.0, at.1));
        }
        self.blocks.push(Block {
            kind,
            foreign: self.foreign.clone(),
            select: self.select,
            submit: self.submit,
            otherwise: false,
            cases: 0,
            at,
        });
        Ok(())
    }

    fn innermost(&self, kind: Kind) -> Option<usize> {
        let index = self.blocks.len().checked_sub(1)?;
        (self.blocks[index].kind == kind).then_some(index)
    }

    fn balanced(&self, block: usize, at: Range) -> Result<(), Bad> {
        let open = &self.blocks[block];
        if open.foreign == self.foreign && open.select == self.select && open.submit == self.submit
        {
            Ok(())
        } else {
            Err(self.reject(
                "A block opens and closes svg, math, select and on:submit forms equally",
                at.0,
                at.1,
            ))
        }
    }

    /// The offset after the `>` of a declaration, bogus comment or end tag,
    /// none of which fills a slot.
    fn skip(&self, at: usize) -> Result<usize, Bad> {
        let rest = &self.source[at..];
        let Some(n) = rest.find('>') else {
            return Err(self.reject("This markup is not closed", at, at + 2));
        };
        let named = rest[2..].starts_with(|c: char| c.is_ascii_alphabetic());
        if (self.typed || !named) && holds_brace(&rest[..n]) {
            return Err(self.reject("A slot cannot appear here", at, at + n + 1));
        }
        Ok(at + n + 1)
    }

    /// Markup at `at`. Only a comment may hold the text of a `k:` tag.
    fn markup(&mut self, at: usize) -> Result<usize, Bad> {
        let next = self.element(at)?;
        let source = self.source;
        if !source[at..].starts_with("<!--")
            && let Some(found) = (at..next).find(|&i| k_tag(source, i))
        {
            return Err(self.reject("A k: tag belongs in element text", found, found + 3));
        }
        Ok(next)
    }

    fn element(&mut self, at: usize) -> Result<usize, Bad> {
        let source = self.source;
        let rest = &source[at..];
        if let Some(body) = rest.strip_prefix("<!--") {
            let len = comment_len(body);
            let closed = body.starts_with('>')
                || body.starts_with("->")
                || body[..len].ends_with("-->")
                || body[..len].ends_with("--!>");
            if !closed {
                return Err(self.reject("A comment is not closed", at, at + 4));
            }
            if self.page_blank(at) {
                self.page_from = at + 4 + len;
            }
            return Ok(at + 4 + len);
        }
        if rest.starts_with("<![CDATA[") {
            return Err(self.reject("A view holds no CDATA section", at, at + 9));
        }
        if self.page != Document::Absent
            && let Some(next) = self.document(at)?
        {
            return Ok(next);
        }
        if rest.starts_with("<!") || rest.starts_with("<?") {
            return self.skip(at);
        }
        if let Some(tail) = rest.strip_prefix("</") {
            let next = self.skip(at)?;
            if tail.starts_with(|c: char| c.is_ascii_alphabetic()) {
                // A quoted `>` would not end the tag in a browser.
                if source[at + 2..next - 1].contains(['"', '\'', '<']) {
                    return Err(self.reject("An end tag holds only its name", at, next));
                }
                // `</br>` would start the body too.
                if self.page == Document::Head
                    && !["script", "style", "noscript", "template"]
                        .iter()
                        .any(|name| closes(source, at, name))
                {
                    return Err(self.reject("This element does not belong in head", at, next));
                }
                for name in ["svg", "math"] {
                    if closes(source, at, name)
                        && self.foreign.last().is_some_and(|open| open == name)
                    {
                        self.foreign.pop();
                    }
                }
                if closes(source, at, "select") {
                    self.select = false;
                    self.chosen = None;
                }
                if closes(source, at, "form") {
                    if self.submit.take().is_some() && self.live().is_some() {
                        self.complete();
                        self.flush(next);
                        self.push(Piece::Close, next, next)?;
                    }
                    self.form = false;
                }
            }
            return Ok(next);
        }
        if !rest[1..].starts_with(|c: char| c.is_ascii_alphabetic()) {
            self.head_text(at, at + 1)?;
            return Ok(at + 1);
        }
        let outer = self.submit;
        let (next, name) = self.tag(at)?;
        if self.page == Document::Head && !listed("link meta script style noscript template", &name)
        {
            return Err(self.reject("This element does not belong in head", at, next));
        }
        self.form |= name == "form";
        // A browser ignores `</form>` in there, so the two would disagree.
        if name == "template" && outer.is_some() {
            return Err(self.reject("An on:submit form holds no template", at, next));
        }
        if outer.is_none() && self.submit.is_some() {
            self.flush(next);
            self.push(Piece::Hidden, next, next)?;
        }
        if !self.foreign.is_empty() {
            // An svg icon's description: literal text with no markup or slot.
            if name == "desc" {
                return plain_label(source, next, &name)
                    .ok_or_else(|| self.reject("A desc in svg holds only plain text", at, next));
            }
            // A browser parses what these hold as HTML again.
            if listed("foreignobject mi mo mn ms mtext annotation-xml", &name) {
                return Err(self.reject("svg and math hold no HTML elements", at, next));
            }
        }
        match name.as_str() {
            "svg" | "math" => {
                if self.foreign.len() >= MAX_FOREIGN {
                    return Err(self.reject("svg and math nest too deeply", at, next));
                }
                self.foreign.push(name);
                Ok(next)
            }
            "select" => {
                self.select = true;
                Ok(next)
            }
            // An older parser ignores `</select>` inside a template.
            "template" if self.select => Err(self.reject("A select holds no template", at, next)),
            "plaintext" => Err(self.reject("A view holds no plaintext element", at, next)),
            // Raw text to a browser (`noscript` when scripting is on).
            _ if listed("script style xmp iframe noembed noframes noscript", &name) => {
                if name == "script"
                    && let Some(end) = self.json(next)?
                {
                    return Ok(end);
                }
                let end = self.raw(next, &name)?;
                self.foreign_body(next, end)?;
                if name == "noscript" {
                    self.noscript(next, end)?;
                }
                Ok(end)
            }
            "textarea" | "title" => {
                let end = self.rcdata(next, &name)?;
                self.foreign_body(next, end)?;
                if let Some(input) = self.area.take() {
                    if !source[next..end].trim().is_empty() {
                        return Err(self.reject("bind writes this text", next, end));
                    }
                    self.flush(next);
                    self.push(Piece::Area(input), next, end)?;
                }
                Ok(end)
            }
            _ => Ok(next),
        }
    }

    /// Whether a `head` or `body` of the page may start or end at `at`: outside
    /// every other block, after nothing but blank text and comments.
    #[inline(never)]
    fn page_blank(&self, at: usize) -> bool {
        !self.raw && self.blocks.len() == 1 && self.source[self.page_from..at].trim().is_empty()
    }

    /// A browser starts the body at the first text in a `<head>`.
    #[inline(never)]
    fn head_text(&self, from: usize, to: usize) -> Result<(), Bad> {
        let text = &self.source[from..to];
        if self.page == Document::Head && !text.bytes().all(blank) {
            return Err(self.reject("Text does not belong in head", from, to));
        }
        Ok(())
    }

    /// The parts of a `k:page` that a view may write once, and what the library
    /// writes instead. `None` is any other markup.
    #[inline(never)]
    fn document(&mut self, at: usize) -> Result<Option<usize>, Bad> {
        let source = self.source;
        let opened = |name: &str| {
            let tail = source.as_bytes()[at + 1..].get(..=name.len());
            tail.is_some_and(|t| {
                t[..name.len()].eq_ignore_ascii_case(name.as_bytes())
                    && (blank(t[name.len()]) || matches!(t[name.len()], b'>' | b'/'))
            })
        };
        let whole = !self.raw && self.blocks.len() == 1;
        let refused = |this: &Self| Err(this.reject("k:page writes this", at, at + 2));
        if source[at..].starts_with("<!") || closes(source, at, "html") {
            return refused(self);
        }
        for (name, open, after) in [
            ("head", Document::Head, Document::Rest),
            ("body", Document::Body, Document::End),
        ] {
            if !closes(source, at, name) {
                continue;
            }
            if !whole || self.page != open {
                return refused(self);
            }
            let next = self.skip(at)?;
            if source[at + 2..next - 1].trim_end().len() != name.len() {
                return Err(self.reject("An end tag holds only its name", at, next));
            }
            self.balanced(0, (at, next))?;
            if after == Document::Rest {
                self.flush(at);
                self.push(Piece::End, at, next)?;
            }
            self.page = after;
            self.page_from = next;
            return Ok(Some(next));
        }
        if opened("head") {
            if self.page != Document::Start || !self.page_blank(at) {
                return Err(self.reject("Write one head, first in k:page", at, at + 5));
            }
            let next = at + "<head>".len();
            if source.as_bytes()[next - 1] != b'>' {
                return Err(self.reject("The head of a k:page takes no attributes", at, next));
            }
            self.flush(at);
            self.push(Piece::Head, at, next)?;
            self.page = Document::Head;
            return Ok(Some(next));
        }
        if opened("body") {
            if !matches!(self.page, Document::Start | Document::Rest) || !self.page_blank(at) {
                return Err(self.reject(
                    "Write one body, around everything after the head",
                    at,
                    at + 5,
                ));
            }
            let (next, _) = self.tag(at)?;
            self.pieces.push(Piece::Body);
            self.page = Document::Body;
            return Ok(Some(next));
        }
        Ok(None)
    }

    /// With scripting off a `noscript` body is markup, so both readings must
    /// end it at the same `</noscript`: every tag closes inside the body, and
    /// nothing in it starts a comment or another raw text element. A tag there
    /// takes no slot.
    fn noscript(&mut self, mut at: usize, to: usize) -> Result<(), Bad> {
        while let Some(found) = self.source[at..to].find('<') {
            self.head_text(at, at + found)?;
            at += found;
            let rest = &self.source[at..to];
            let next = if let Some(name) = rest.strip_prefix("</") {
                if !name.starts_with(|c: char| c.is_ascii_alphabetic()) {
                    at += 1;
                    continue;
                }
                rest.find('>')
                    .filter(|&end| !rest[..end].contains(['"', '\'']))
                    .map(|end| at + end + 1)
            } else if rest[1..].starts_with(|c: char| c.is_ascii_alphabetic()) {
                let slots = (self.count, self.bound.len());
                let (next, name) = self.tag(at)?;
                let plain = !listed(
                    "script style xmp iframe noembed noframes textarea title plaintext svg math select",
                    &name,
                );
                (next <= to && plain && (self.count, self.bound.len()) == slots).then_some(next)
            } else if rest.starts_with("<!") || rest.starts_with("<?") {
                None
            } else {
                Some(at + 1)
            };
            at = next.ok_or_else(|| {
                self.reject("A noscript body holds only complete plain tags", at, to)
            })?;
        }
        Ok(())
    }

    /// Inside `svg`, `math` and `select` a browser may read `title`, `style`
    /// and the like as markup, not text. Without a `<` both readings agree.
    fn foreign_body(&self, from: usize, to: usize) -> Result<(), Bad> {
        if (self.select || !self.foreign.is_empty())
            && let Some(at) = self.source[from..to].find('<')
        {
            return Err(self.reject(
                "This element holds no markup here",
                from + at,
                from + at + 1,
            ));
        }
        Ok(())
    }

    /// The body of a JSON script that opens with a slot, which is all of it.
    /// `None` is a body to copy as written.
    fn json(&mut self, from: usize) -> Result<Option<usize>, Bad> {
        let source = self.source;
        let space = |at: usize| at + source[at..].bytes().take_while(|b| blank(*b)).count();
        let at = space(from);
        let data = self.typed && !self.raw && self.data == Some(true);
        if !data || !self.foreign.is_empty() || self.select || !opens(source, at) {
            return Ok(None);
        }
        let end = space(self.slot(at, Site::Json)?);
        if !closes(source, end, "script") {
            return Err(self.reject("A JSON script holds one slot and nothing else", at, end));
        }
        Ok(Some(end))
    }

    /// A body copied as written, up to `</name`.
    fn raw(&self, from: usize, name: &str) -> Result<usize, Bad> {
        let source = self.source;
        for (at, c) in source[from..].char_indices().map(|(i, c)| (from + i, c)) {
            if c == '<' && closes(source, at, name) {
                if name == "script" && source[from..at].contains("<!--") {
                    return Err(self.reject("A script holds no <!-- comment opener", from, at));
                }
                return Ok(at);
            }
            if c == '{' && !source[..at].ends_with('\\') {
                let found = word(&source[at + 1..]);
                let after = &source[at + 1 + found.len()..];
                if (self.names.iter().any(|n| n == found) || self.acts(found))
                    && after.starts_with(['}', '.'])
                {
                    return Err(self.reject(
                        "A raw text body takes no slots",
                        at,
                        at + found.len() + 2,
                    ));
                }
            }
        }
        Err(self.reject("A raw text element is not closed", from, from))
    }

    /// Text that holds slots but no markup, up to `</name`.
    fn rcdata(&mut self, mut at: usize, name: &str) -> Result<usize, Bad> {
        let source = self.source;
        let end = format!("</{name}");
        while at < source.len() {
            match source.as_bytes()[at] {
                b'\\' if source.as_bytes().get(at + 1) == Some(&b'{') => at += 2,
                b'{' if opens(source, at) => {
                    let before = &source.as_bytes()[..at];
                    let end = end.as_bytes();
                    if (1..=end.len()).any(|n| {
                        before.len() >= n
                            && before[before.len() - n..].eq_ignore_ascii_case(&end[..n])
                    }) {
                        return Err(self.reject("A slot cannot finish an end tag", at, at + 1));
                    }
                    at = self.slot(at, Site::Rcdata)?;
                }
                b'<' if closes(source, at, name) => return Ok(at),
                _ => at += source[at..].chars().next().map_or(1, char::len_utf8),
            }
        }
        Err(self.reject("A title or textarea is not closed", at, at))
    }

    /// A start tag at `at`, which holds `<`. Returns the index after `>` and
    /// the lower-case tag name.
    fn tag(&mut self, start: usize) -> Result<(usize, String), Bad> {
        let source = self.source;
        let bytes = source.as_bytes();
        let mut at = start + 1;
        while at < bytes.len() && !blank(bytes[at]) && !matches!(bytes[at], b'/' | b'>') {
            at += 1;
        }
        if holds_brace(&source[start..at]) {
            return Err(self.reject("A slot cannot name a tag", start, at));
        }
        let name = source[start + 1..at].to_ascii_lowercase();
        if name == "base" && self.component().is_some() {
            return Err(self.reject("A component holds no base element", start, at));
        }
        if name == "form" && self.submit.is_some() {
            return Err(self.reject("A form holds no other form", start, at));
        }
        // An svg has titles of its own.
        if self.page != Document::Absent
            && (listed("html base", &name) || name == "title" && self.foreign.is_empty())
        {
            return Err(self.reject("k:page writes this", start, at));
        }
        self.sent = Sent::default();
        let mut last = at;
        self.data = None;
        self.relied = false;
        self.sink = if name == "script" {
            Sink::Asset
        } else {
            Sink::Unknown
        };
        loop {
            while at < bytes.len() && (blank(bytes[at]) || bytes[at] == b'/') {
                at += 1;
            }
            if at >= bytes.len() {
                return Err(self.reject("A tag is not closed", start, start + 1));
            }
            if bytes[at] == b'>' {
                self.control(&name, last)?;
                return Ok((at + 1, name));
            }
            let from = at;
            // A stray `=` starts a name in HTML.
            at += 1;
            while at < bytes.len() && !blank(bytes[at]) && !matches!(bytes[at], b'=' | b'/' | b'>')
            {
                at += 1;
            }
            if holds_brace(&source[from..at]) {
                return Err(self.reject("A slot cannot name an attribute", from, at));
            }
            if at - from > MAX_ATTRIBUTE {
                return Err(self.reject("Attribute name is too long", from, at));
            }
            let attribute = source[from..at].to_ascii_lowercase();
            // A slot before this one was read without it.
            if self.relied && listed("rel name property http-equiv", &attribute) {
                return Err(self.reject("Write this attribute before the slot", from, at));
            }
            // `on:submit` comes first, so it is known here.
            if name == "form"
                && self.submit.is_some()
                && listed("method action enctype", &attribute)
            {
                return Err(self.reject("on:submit writes this", from, at));
            }
            // A component's forms carry a token, which these send elsewhere or
            // put in the address.
            if self.component().is_some() && listed("formaction formmethod", &attribute) {
                return Err(self.reject("The form decides where it posts", from, at));
            }
            if listed("form checked selected", &attribute) {
                self.sent.odd.get_or_insert((from, at));
            }
            let mut value = (from, at);
            while at < bytes.len() && blank(bytes[at]) {
                at += 1;
            }
            // As text these would leave a control that does nothing.
            let named = !self.raw
                && self.typed
                && self.component().is_some()
                && (listed("on:click bind", &attribute)
                    || attribute.starts_with("bind.")
                    || self.acting(&attribute));
            if bytes.get(at) != Some(&b'=') {
                last = value.1;
                match attribute.as_str() {
                    "disabled" => self.sent.disabled = Some(value),
                    "multiple" => self.sent.multiple = Some(value),
                    _ => {}
                }
                // A word of the `bind` beside it.
                if named && attribute.starts_with("bind.") && self.live().is_some() {
                    self.words(&attribute, value.0, value.1)?;
                    self.flush(value.0);
                    self.from = value.1;
                    continue;
                }
                if named {
                    return Err(self.reject("Write the name in braces", from, value.1));
                }
                if attribute == "name" {
                    self.sent.name = self.sent.name.or(Some((value.1, value.1)));
                }
                // An empty `type` is a script that runs.
                if attribute == "type" {
                    self.data.get_or_insert(false);
                }
                continue;
            }
            at += 1;
            while at < bytes.len() && blank(bytes[at]) {
                at += 1;
            }
            if named && !opens(source, at) {
                return Err(self.reject("Write the name in braces", from, value.1));
            }
            match bytes.get(at) {
                Some(&quote @ (b'"' | b'\'')) => {
                    at += 1;
                    value.0 = at;
                    while at < bytes.len() && bytes[at] != quote {
                        if bytes[at] == b'\\' && bytes.get(at + 1) == Some(&b'{') {
                            at += 2;
                        } else if self.typed && attribute == "style" && opens(source, at) {
                            at = self.style(value.0, quote)?;
                        } else if self.typed
                            && opens(source, at)
                            && (listed(PAINTS, &attribute) || listed(REFERENCES, &attribute))
                        {
                            at = self.paint(&attribute, value.0, at, quote)?;
                        } else if opens(source, at) {
                            let context = self.quoted(&name, &attribute, value.0, at, quote)?;
                            at = self.slot(at, context)?;
                        } else {
                            at += source[at..].chars().next().map_or(1, char::len_utf8);
                        }
                    }
                    if at >= bytes.len() {
                        return Err(self.reject("A tag is not closed", start, start + 1));
                    }
                    value.1 = at;
                    at += 1;
                }
                Some(_) if opens(source, at) => {
                    value.0 = at;
                    at = self.bare(&name, &attribute, from, at)?;
                    value.1 = at;
                }
                Some(_) => {
                    value.0 = at;
                    while at < bytes.len() && !blank(bytes[at]) && bytes[at] != b'>' {
                        if opens(source, at) {
                            return Err(self.reject(
                                "A slot is the whole of an unquoted value",
                                at,
                                at + 1,
                            ));
                        }
                        at += source[at..].chars().next().map_or(1, char::len_utf8);
                    }
                    value.1 = at;
                }
                None => {}
            }
            last = at;
            // A browser would read a reference as the character it names.
            if self.page != Document::Absent
                && (name == "meta" && listed("name property http-equiv", &attribute)
                    || name == "link" && attribute == "rel")
                && source[value.0..value.1].contains('&')
            {
                return Err(self.reject("Write this value without &", from, at));
            }
            if self.page != Document::Absent && self.writes(&name, &attribute, value) {
                return Err(self.reject("k:page writes this from its value", from, at));
            }
            let sink = Self::describes(&name, &attribute, &source[value.0..value.1]);
            if sink > self.sink {
                self.sink = sink;
            }
            match attribute.as_str() {
                "name" => self.sent.name = self.sent.name.or(Some(value)),
                "value" => self.sent.value = self.sent.value.or(Some(value)),
                "disabled" => self.sent.disabled = self.sent.disabled.or(Some(value)),
                "multiple" => self.sent.multiple = self.sent.multiple.or(Some(value)),
                "type" => {
                    self.sent.kind = self.sent.kind.or(Some(value));
                    self.data
                        .get_or_insert(listed(DATA, &source[value.0..value.1]));
                }
                _ => {}
            }
        }
    }

    /// Whether the library writes the `link` or `meta` with this attribute.
    #[inline(never)]
    fn writes(&self, tag: &str, attribute: &str, value: Range) -> bool {
        let value = self.source[value.0..value.1].trim().to_ascii_lowercase();
        match (tag, attribute) {
            ("link", "hreflang") | ("meta", "charset") => true,
            ("link", "rel") => value.split_ascii_whitespace().any(|w| w == "canonical"),
            ("meta", "name" | "property" | "http-equiv") => listed(WRITTEN, &value),
            _ => false,
        }
    }

    /// Whether the address at `from` stays on this host and in its literal
    /// folders, whatever name the slot at `at` holds.
    fn local(&self, from: usize, at: usize, quote: u8) -> Result<bool, Bad> {
        let source = self.source;
        let bytes = source.as_bytes();
        if bytes[from] != b'/' || matches!(bytes.get(from + 1), Some(b'/' | b'\\')) {
            return Ok(false);
        }
        // The slot would finish an escape that starts right before it.
        let mut before = source[from..at].bytes().rev();
        let last = before.next();
        if last == Some(b'%')
            || last.is_some_and(|b| b.is_ascii_hexdigit()) && before.next() == Some(b'%')
        {
            return Ok(false);
        }
        let mut i = from;
        while i < bytes.len() && !matches!(bytes[i], b'?' | b'#') && bytes[i] != quote {
            if opens(source, i) {
                i = self.close(i)? + 1;
                continue;
            }
            if matches!(bytes[i], b'&' | b'\\') || bytes[i].is_ascii_control() {
                return Ok(false);
            }
            i += 1;
        }
        Ok(true)
    }

    /// Whether a slot in this attribute is plain text to a browser.
    fn names(&self, attribute: &str) -> bool {
        allowed(attribute) || self.typed && attribute == "hreflang"
    }

    /// `attribute={value}` of `tag`, which starts at `name` and whose brace is
    /// at `at`.
    fn bare(&mut self, tag: &str, attribute: &str, name: usize, at: usize) -> Result<usize, Bad> {
        let close = self.close(at)?;
        let end = close + 1;
        let tail = &self.source[end..];
        let ends =
            tail.starts_with("/>") || tail.bytes().next().is_some_and(|b| blank(b) || b == b'>');
        let flag = self.typed && listed(BOOLEAN, attribute);
        // Only a component declares actions.
        if self.typed
            && self.component().is_some()
            && (attribute == "bind" || attribute.starts_with("bind."))
        {
            return self.bind(tag, attribute, name, at, close);
        }
        if ends && self.acting(attribute) {
            return self.heard(tag, name, at, close);
        }
        let submit = attribute == "on:submit";
        // `on:click` names the event of the only control a page has: a button.
        let control = self.typed
            && (submit || listed("on on:click", attribute))
            && self
                .component()
                .is_some_and(|c| c.live.is_some() || !c.actions.is_empty());
        let takes = if self.typed {
            (flag || control || self.names(attribute))
                && retired(&self.source[at + 1..close]).is_none()
        } else {
            attribute == "on"
        };
        if !ends || !takes {
            return Err(self.reject("Quote an attribute value that holds a slot", at, end));
        }
        if !self.typed {
            return self.slot(at, Site::Handler);
        }
        if !(self.foreign.is_empty() || self.vector() && self.names(attribute)) {
            return Err(self.reject("A slot cannot appear inside svg or math", at, end));
        }
        if control {
            let live = self.live().is_some();
            if live {
                self.call(at, close)?;
            } else {
                self.name(at, close, &Site::Handler)?;
            }
            if submit {
                if !live {
                    return Err(self.reject(
                        "on:submit needs a component library that draws live pages",
                        name,
                        end,
                    ));
                }
                // The library reads the start of the tag, so this comes first.
                let start = self.source[..name].trim_end();
                if tag != "form" || !start.ends_with("<form") {
                    return Err(self.reject(
                        "Write on:submit first, as in <form on:submit={name}>",
                        name,
                        end,
                    ));
                }
                if self.select || self.form {
                    return Err(self.reject(
                        "A form cannot start inside a select or another form",
                        name,
                        end,
                    ));
                }
                self.flush(start.len());
                let call = (at + 1, close);
                self.push(Piece::Open(call, vec![], false, String::new()), at, end)?;
                self.submit = Some(call);
                self.open = Form {
                    depth: self.blocks.len(),
                    bound: self.bound.len(),
                    piece: self.pieces.len() - 1,
                };
                return Ok(end);
            }
            if tag != "button" {
                return Err(self.reject("Only a button takes on=", at, end));
            }
            if live {
                if self.sent.press.is_some() {
                    return Err(self.reject("A button has one action", at, end));
                }
                self.flush(name);
                self.from = end;
                self.sent.press = Some((at + 1, close));
                return Ok(end);
            }
        }
        self.flush(name);
        let code = (at + 1, close);
        let attribute = attribute.to_owned();
        let piece = if control {
            Piece::Control(code)
        } else if flag {
            Piece::Bool(attribute, code)
        } else {
            Piece::Nullable(attribute, code)
        };
        self.push(piece, at, end)?;
        Ok(end)
    }

    /// A quoted `style` that starts at `from` and holds a slot: declarations
    /// whose names are literal. Returns the index of the closing quote.
    ///
    /// The library lets a slot be one token of letters, digits, `#`, `.`, `%`
    /// and `-`, so what is left to check is the text around it: a slot is in a
    /// value, starts its token (after a sign at most) and never names a function.
    fn style(&mut self, from: usize, quote: u8) -> Result<usize, Bad> {
        let source = self.source;
        let bytes = source.as_bytes();
        let part = |b: &u8| b.is_ascii_alphanumeric() || b"-_.%".contains(b);
        let (mut at, mut start, mut value, mut depth) = (from, from, false, 0usize);
        while at < bytes.len() && bytes[at] != quote {
            let ok = match bytes[at] {
                b'{' if opens(source, at) => {
                    // A sign belongs to a number, never to a longer name.
                    let sign = usize::from(bytes[at - 1] == b'-' && at > from + 1);
                    let before = bytes[at - 1 - sign];
                    let bang = source[start..at].trim_end().ends_with('!');
                    let end = self.close(at)? + 1;
                    let tail = bytes[end..].iter().take_while(|b| part(b)).count();
                    let after = bytes.get(end + tail);
                    if !value
                        || bang
                        || !(blank(before) || b":,(+*/".contains(&before))
                        || matches!(after, Some(b'(' | b'{'))
                    {
                        return Err(self.reject(
                            "A slot in style is one whole value, or a number and its unit",
                            at,
                            end,
                        ));
                    }
                    at = self.slot(at, Site::Css)?;
                    continue;
                }
                b';' => {
                    (start, value) = (at + 1, false);
                    depth == 0
                }
                b':' => {
                    let name = source[start..at].trim();
                    let named = name
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b));
                    let first = !value;
                    value = true;
                    first && named && !name.is_empty()
                }
                b'(' => {
                    depth += 1;
                    let head = &source[start..at];
                    let cut = head.rfind(|c: char| !(c.is_ascii_alphanumeric() || c == '-'));
                    let name = &head[cut.map_or(0, |n| n + 1)..];
                    value && (name.is_empty() || listed(FUNCTIONS, &name.to_ascii_lowercase()))
                }
                b')' => {
                    depth = depth.wrapping_sub(1);
                    depth != usize::MAX
                }
                b'/' => bytes.get(at + 1) != Some(&b'*'),
                b => styled(b),
            };
            if !ok {
                let end = at + source[at..].chars().next().map_or(1, char::len_utf8);
                return Err(self.reject("A style with a slot cannot hold this", at, end));
            }
            at += 1;
        }
        if depth != 0 {
            return Err(self.reject("A bracket in this style is not closed", from, at));
        }
        Ok(at)
    }

    /// `fill="{color}"` or `fill="url(#{id})"`, with its first slot at `at` in
    /// the value that starts at `from`. Returns the index of the closing quote.
    fn paint(&mut self, attribute: &str, from: usize, at: usize, quote: u8) -> Result<usize, Bad> {
        let source = self.source;
        let bytes = source.as_bytes();
        let mut next = from;
        if at == from && listed(PAINTS, attribute) {
            next = self.slot(at, Site::Css)?;
        } else if source[from..].starts_with("url(#") {
            next += 5;
            while next < bytes.len() && bytes[next] != b')' {
                if opens(source, next) {
                    next = self.slot(next, Site::Path(attribute.to_owned()))?;
                } else if bytes[next].is_ascii_alphanumeric() || b"-_".contains(&bytes[next]) {
                    next += 1;
                } else {
                    break;
                }
            }
            next = if bytes.get(next) == Some(&b')') {
                next + 1
            } else {
                from
            };
        }
        if next == from || bytes.get(next) != Some(&quote) {
            let end = self.close(at)? + 1;
            return Err(self.reject(
                "Expected one slot, or url(#id) with slots in the id",
                at,
                end,
            ));
        }
        Ok(next)
    }

    /// The context of a slot at `at` in the quoted value starting at `value`.
    fn quoted(
        &mut self,
        tag: &str,
        attribute: &str,
        value: usize,
        at: usize,
        quote: u8,
    ) -> Result<Site, Bad> {
        if self.names(attribute) {
            return Ok(Site::Attribute(attribute.to_owned()));
        }
        if self.typed && listed(NUMBERS, attribute) {
            return Ok(Site::Number);
        }
        if self.vector() && listed(SHAPES, attribute) {
            return Ok(Site::Attribute(attribute.to_owned()));
        }
        // Its `rel`, `name` or `property` decided this slot.
        self.relied |= matches!(tag, "link" | "meta");
        let source = self.source;
        let refused = || {
            self.reject(
                "A slot cannot appear in this attribute",
                at,
                self.close(at).map_or(at + 1, |c| c + 1),
            )
        };
        let mut kind = attribute;
        if !matches!(
            (tag, attribute),
            ("a", "href") | ("img", "src") | ("form", "action")
        ) {
            let head = matches!(
                (tag, attribute),
                ("link", "href") | ("meta", "content") | ("script", "src")
            );
            if !head || !self.typed || !self.foreign.is_empty() {
                return Err(refused());
            }
            match self.sink {
                Sink::Text => {
                    return Ok(Site::Attribute(attribute.to_owned()));
                }
                // The library allows `src` only http, https and relative URLs.
                Sink::Page => kind = "src",
                Sink::Asset => {
                    if !self.local(value, at, quote)? {
                        return Err(self.reject(
                            "Start this address with a literal /, as in /assets/{name}.js",
                            at,
                            self.close(at).map_or(at + 1, |c| c + 1),
                        ));
                    }
                    return Ok(Site::Asset);
                }
                Sink::Unknown | Sink::Refused => return Err(refused()),
            }
        }
        if at != value {
            // Browsers decode references and drop tabs and newlines before
            // they read a URL, so the literal prefix holds neither.
            let head = &source[value..source[value..at].find('{').map_or(at, |n| value + n)];
            let rooted = head.starts_with('/') && !head[1..].starts_with(['/', '\\'])
                || head.starts_with(['#', '?']);
            let clean = !head.contains(|c: char| c == '&' || c.is_control());
            return if clean && (rooted || opens(source, value)) {
                Ok(Site::Path(kind.to_owned()))
            } else {
                Err(refused())
            };
        }
        let after = self.close(at)? + 1;
        let next = match source[after..].chars().next() {
            Some(c) if c as u32 == u32::from(quote) || opens(source, after) => String::new(),
            Some('\\') if source[after + 1..].starts_with('{') => "{".to_owned(),
            Some(c) => c.to_string(),
            None => String::new(),
        };
        // The literal text after the slot cannot add a scheme or an authority:
        // the library checks the slot's value alone.
        let mut i = after;
        while i < source.len() && source.as_bytes()[i] != quote {
            if opens(source, i) {
                i = self.close(i)? + 1;
                continue;
            }
            let c = source[i..].chars().next().unwrap_or(' ');
            match c {
                '/' | '?' | '#' => break,
                _ if c == ':' || c == '&' || c.is_control() => {
                    return Err(self.reject(
                        "A URL slot cannot be followed by this character",
                        at,
                        i + 1,
                    ));
                }
                _ => i += c.len_utf8(),
            }
        }
        Ok(Site::Url(kind.to_owned(), next))
    }

    fn run(&mut self) -> Result<(), Bad> {
        let source = self.source;
        let bytes = source.as_bytes();
        let mut at = 0;
        while at < bytes.len() {
            if bytes[at] == b'\\' && bytes.get(at + 1) == Some(&b'{') {
                self.head_text(at, at + 2)?;
                at += 2;
            } else if opens(source, at) {
                at = self.unit(at)?;
            } else if k_tag(source, at) {
                at = self.directive(at)?;
            } else if bytes[at] == b'<' {
                at = self.markup(at)?;
            } else {
                let c = source[at..].chars().next().unwrap_or(' ');
                self.head_text(at, at + c.len_utf8())?;
                at += c.len_utf8();
            }
        }
        self.flush(source.len());
        if let Some(block) = self.blocks.last() {
            return Err(self.reject("This k: block is not closed", block.at.0, block.at.1));
        }
        if !self.foreign.is_empty() {
            return Err(self.reject("svg or math is not closed", source.len(), source.len()));
        }
        if let Some((from, to)) = self.submit {
            return Err(self.reject("This form is not closed", from - 1, to + 1));
        }
        let text = source.trim_end_matches(|c: char| c.is_ascii_whitespace());
        if partial(text) {
            return Err(self.reject("The view ends inside markup", text.len(), text.len()));
        }
        Ok(())
    }
}

/// Split and check `source`, which starts at byte `base` of its file. The
/// outer literal text is trimmed.
fn scan(
    source: &str,
    base: usize,
    typed: bool,
    params: &[&str],
    component: Option<&Component<'_>>,
) -> Result<Vec<Piece>, Rejection> {
    let mut scan = Scan {
        source,
        base,
        typed,
        component,
        names: params
            .iter()
            .chain(component.iter().filter(|_| typed).flat_map(|c| &c.computed))
            .map(|p| (*p).to_owned())
            .collect(),
        pieces: vec![],
        from: 0,
        count: 0,
        foreign: vec![],
        select: false,
        submit: None,
        form: false,
        open: Form::default(),
        raw: false,
        bound: vec![],
        chosen: None,
        area: None,
        sent: Sent::default(),
        data: None,
        sink: Sink::Unknown,
        relied: false,
        dragged: false,
        page: Document::Absent,
        page_from: 0,
        blocks: vec![],
    };
    if source.len() > MAX_SOURCE {
        return Err(*scan.reject("The view is too large", 0, 1));
    }
    scan.run().map_err(|rejection| *rejection)?;
    Ok(scan.pieces)
}

/// Split and check a typed view's `source`, which starts at byte `base` of its
/// file. The outer literal text is trimmed.
pub(crate) fn typed(
    source: &str,
    base: usize,
    params: &[&str],
    component: Option<&Component<'_>>,
) -> Result<Vec<Piece>, Rejection> {
    let mut pieces = scan(source, base, true, params, component)?;
    let space = |c: char| c.is_ascii_whitespace();
    if let Some(Piece::Static(text)) = pieces.first_mut() {
        *text = text.trim_start_matches(space).to_owned();
    }
    // Text before these is blank, so the content starts after it.
    let layout = pieces
        .iter()
        .position(|p| matches!(p, Piece::Block(Directive::Layout | Directive::Page, ..)));
    if let Some(Piece::Static(text)) = layout.and_then(|i| pieces.get_mut(i + 1)) {
        *text = text.trim_start_matches(space).to_owned();
    }
    if let Some(Piece::Static(text)) = pieces.last_mut() {
        *text = text.trim_end_matches(space).to_owned();
    }
    Ok(pieces)
}

/// Where the `</name` that ends literal text with no markup or slot starts.
fn plain_label(source: &str, from: usize, name: &str) -> Option<usize> {
    let end = from + source[from..].find('<')?;
    let text = &source[from..end];
    let literal = !text
        .match_indices('{')
        .any(|(at, _)| !text[..at].ends_with('\\') && opens(text, at));
    (literal && closes(source, end, name)).then_some(end)
}

/// Whether `</name` (any case) followed by a tag end starts at `at`.
fn closes(source: &str, at: usize, name: &str) -> bool {
    let tail = source.as_bytes();
    let n = name.len();
    tail.get(at..at + 2 + n).is_some_and(|w| {
        w[0] == b'<' && w[1] == b'/' && w[2..].eq_ignore_ascii_case(name.as_bytes())
    }) && tail
        .get(at + 2 + n)
        .is_none_or(|b| blank(*b) || matches!(b, b'>' | b'/'))
}

/// Length of a comment body after `<!--`, including its end. HTML ends it at
/// `-->` or `--!>`, and `<!-->` and `<!--->` close at once.
fn comment_len(body: &str) -> usize {
    if body.starts_with('>') {
        return 1;
    }
    if body.starts_with("->") {
        return 2;
    }
    let bytes = body.as_bytes();
    let mut at = 0;
    while at + 2 < bytes.len() + 1 {
        if body[at..].starts_with("-->") {
            return at + 3;
        }
        if body[at..].starts_with("--!>") {
            return at + 4;
        }
        at += 1;
        while at < bytes.len() && !body.is_char_boundary(at) {
            at += 1;
        }
    }
    body.len()
}

/// Check every reference in `source`, which starts at byte `base` of its
/// file. `slots` and the component's actions are the declared names. Returns the
/// references in source order.
pub(crate) fn check(
    source: &str,
    base: usize,
    slots: &[&str],
    component: Option<&Component<'_>>,
) -> Result<Vec<Reference>, Rejection> {
    let mut found = vec![];
    for piece in scan(source, base, false, slots, component)? {
        let Piece::Slot((from, to), site) = piece else {
            continue;
        };
        let mut parts = source[from..to].split('.');
        found.push(Reference {
            name: parts.next().unwrap_or_default().to_owned(),
            path: parts.map(str::to_owned).collect(),
            span: (base + from - 1, base + to + 1),
            // A view kept as source has one kind of text.
            site: if site == Site::Rcdata {
                Site::Text
            } else {
                site
            },
        });
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SLOTS: &[&str] = &["count", "label", "book"];
    fn handlers() -> Component<'static> {
        Component {
            actions: vec![
                ("increment", vec![]),
                ("rename", vec![("title", true), ("count", true)]),
            ],
            ..Component::default()
        }
    }

    fn ok(source: &str) -> Vec<Reference> {
        check(source, 0, SLOTS, Some(&handlers())).unwrap()
    }

    fn code(source: &str) -> &'static str {
        check(source, 0, SLOTS, Some(&handlers())).unwrap_err().code
    }

    #[test]
    fn slots_and_handlers_are_found_in_source_order() {
        let found = ok("<h2>{label}</h2><p>{count}</p><button on={increment}>+1</button>");
        let names: Vec<&str> = found.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names, ["label", "count", "increment"]);
        assert_eq!(found[2].site, Site::Handler);
        assert_eq!(found[0].site, Site::Text);
    }

    #[test]
    fn a_path_keeps_its_root_and_fields() {
        let found = ok("<p>{book.title.text}</p>");
        assert_eq!(found[0].name, "book");
        assert_eq!(found[0].path, ["title", "text"]);
    }

    #[test]
    fn spans_start_at_the_base_offset() {
        let found = check("<p>{count}</p>", 100, SLOTS, Some(&handlers())).unwrap();
        assert_eq!(found[0].span, (103, 110));
    }

    #[test]
    fn unknown_names_are_name_errors() {
        assert_eq!(code("<p>{cnt}</p>"), "KS_NAME");
        assert_eq!(code("<button on={incrment}>+</button>"), "KS_NAME");
    }

    #[test]
    fn a_handler_outside_on_and_a_slot_inside_it_are_view_errors() {
        assert_eq!(code("<p>{increment}</p>"), "KS_VIEW");
        assert_eq!(code("<button on={count}>+</button>"), "KS_VIEW");
        assert_eq!(code("<button on={increment.x}>+</button>"), "KS_VIEW");
    }

    #[test]
    fn urls_scripts_events_and_unquoted_values_refuse_slots() {
        for source in [
            "<a href=\"x{label}\">x</a>",
            "<a href=\"javascript:{label}\">x</a>",
            "<a href=\" {label}\">x</a>",
            "<img src=\"//{label}\">",
            "<img src=\"/\\ {label}\">",
            "<form action='a/{label}'></form>",
            "<link href=\"{label}\">",
            "<base href=\"{label}\">",
            "<area href=\"{label}\">",
            "<iframe src=\"{label}\"></iframe>",
            "<img srcset=\"{label}\">",
            "<button formaction=\"{label}\">x</button>",
            "<p onclick=\"{label}\">x</p>",
            "<p style=\"color: {label}\">x</p>",
            "<input value={label}>",
        ] {
            assert_eq!(code(source), "KS_VIEW", "{source}");
        }
        assert_eq!(ok("<input name=\"label\" value=\"{label}\">").len(), 1);
    }

    #[test]
    fn a_url_slot_is_a_url_first_and_a_path_part_after_a_literal_root() {
        let sites =
            |source: &str| -> Vec<Site> { ok(source).into_iter().map(|r| r.site).collect() };
        let url = |a: &str, next: &str| Site::Url(a.into(), next.into());
        let path = |a: &str| Site::Path(a.into());
        assert_eq!(sites("<a href=\"{label}\">x</a>"), [url("href", "")]);
        assert_eq!(
            sites("<a href=\"{label}/{count}\">x</a>"),
            [url("href", "/"), path("href")]
        );
        assert_eq!(sites("<a href=\"/b/{label}\">x</a>"), [path("href")]);
        assert_eq!(sites("<a href='#{label}'>x</a>"), [path("href")]);
        assert_eq!(sites("<a href=\"?q={label}\">x</a>"), [path("href")]);
        assert_eq!(sites("<img src=\"{label}\">"), [url("src", "")]);
        assert_eq!(
            sites("<form action=\"/go/{label}\"></form>"),
            [path("action")]
        );
    }

    #[test]
    fn review_findings_are_refused() {
        for source in [
            // A slot right after `<` opens or ends a tag.
            "<p>Price <{label}</p>",
            "<p></{label}>",
            // A nested svg cannot end the outer one early.
            "<svg><svg></svg><script>//<![CDATA[</script>]]>alert(\"{label}\")</script>",
            "<svg><svg></svg><p>{label}</p>",
            "<math><svg></svg><p>{label}</p>",
            "<svg><![CDATA[x]]></svg>",
            // A scheme cannot be built across the slot.
            "<a href=\"{label}:{count}\">x</a>",
            "<a href=\"{label}x:y\">x</a>",
            "<a href=\"{label}{count}:y\">x</a>",
            // Code sinks behind data-*.
            "<p data-hx-get=\"{label}\">x</p>",
            "<p data-bind=\"{label}\">x</p>",
            "<p data-ng-click=\"{label}\">x</p>",
        ] {
            assert_eq!(code(source), "KS_VIEW", "{source}");
        }
        assert_eq!(ok("<a href=\"{label}/x:y\">x</a>").len(), 1);
        assert_eq!(ok("<a href=\"{label}?q=a:b\">x</a>").len(), 1);
        assert_eq!(ok("<svg></svg><svg></svg><p>{label}</p>").len(), 1);
        assert_eq!(ok("<svg><svg></svg></svg><p>{label}</p>").len(), 1);
        assert_eq!(
            ok("<p data-id=\"{label}\" data-k=\"{count}\">x</p>").len(),
            2
        );
    }

    #[test]
    fn a_script_or_style_body_refuses_a_declared_name_and_keeps_other_braces() {
        for source in [
            "<script>var t = {label}</script>",
            "<style>p::after { content: \"{count}\" }</style>",
            "<script>go({book.title})</script>",
            "<script>x = {increment}</script>",
        ] {
            assert_eq!(code(source), "KS_VIEW", "{source}");
        }
        assert!(ok("<script>if (a) {return} else {nope}</script>").is_empty());
        assert!(ok("<script>var a = \\{label}</script>").is_empty());
    }

    #[test]
    fn style_script_comments_and_escapes_are_data() {
        let found = ok(
            "<style>.a { color: red } {nope}</style><script>if (x) { y }</script><!-- {gone} -->\\{count} {label}",
        );
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].name, "label");
    }

    #[test]
    fn a_brace_without_a_name_is_literal_and_a_half_reference_is_refused() {
        assert!(ok("<p>{ } {1} {\"a\": 1}</p>").is_empty());
        assert_eq!(code("<p>{count</p>"), "KS_VIEW");
        assert_eq!(code("<p>{count + 1}</p>"), "KS_VIEW");
    }

    #[test]
    fn non_ascii_text_keeps_spans_on_byte_boundaries() {
        let found = check("<p>café {count}</p>", 0, SLOTS, Some(&handlers())).unwrap();
        assert_eq!(
            &"<p>café {count}</p>"[found[0].span.0..found[0].span.1],
            "{count}"
        );
    }

    #[test]
    fn every_prefix_of_a_document_is_checked_without_a_panic() {
        let doc = "<p class=\"é{label}\">café {count} \\{ <!-- { --> <style>{x</style> é<scriptx> <button on={increment}>日本</button> <a href='{label}'>";
        for (end, _) in doc.char_indices().chain([(doc.len(), ' ')]) {
            let _ = check(&doc[..end], 3, SLOTS, Some(&handlers()));
        }
    }
    #[test]
    fn foreign_content_and_script_escapes_refuse_slots() {
        for source in [
            "<svg><title><a href=\"{label}\">x</a></title></svg>",
            "<svg><textarea><script>{label}</script></textarea></svg>",
            "<math><p>{label}</p></math>",
        ] {
            assert_eq!(code(source), "KS_VIEW", "{source}");
        }
        assert_eq!(
            code("<script><!--<script></script>{label}</script>"),
            "KS_VIEW"
        );
        // Leaving the foreign element restores ordinary slots.
        assert_eq!(ok("<svg></svg><p>{label}</p>").len(), 1);
        assert_eq!(ok("<SVG></SVG><p>{label}</p>").len(), 1);
    }

    #[test]
    fn a_slot_cannot_finish_an_rcdata_end_tag() {
        for source in [
            "<textarea></textarea{label}><a href=\"{count}\">x</a></textarea>",
            "<title></TITLE{label}></title>",
            "<textarea></{label}</textarea>",
        ] {
            let at = source.find("{label}").unwrap();
            let found = check(source, 10, SLOTS, Some(&handlers())).unwrap_err();
            assert_eq!((found.code, found.span.0), ("KS_VIEW", at + 10), "{source}");
        }
    }

    #[test]
    fn svg_and_math_refuse_raw_text_and_integration_points() {
        for source in [
            "<svg><title><script>/*</title></svg>*/{label}</script>",
            "<svg><title>{label}</title></svg>",
            "<svg><desc><p></desc></svg>",
            "<svg><title>icon</svg>",
            "<svg><style><a></style></svg>",
            "<svg><foreignObject></foreignObject></svg>",
            "<math><mi></mi></math>",
            "<math><annotation-xml></annotation-xml></math>",
            "<svg><textarea><a></textarea></svg>",
        ] {
            assert_eq!(code(source), "KS_VIEW", "{source}");
        }
        ok(
            "<svg role=\"img\"><title>Close \\{x} { }</title><desc>A cross</desc><path d=\"M0\"/></svg>",
        );
        let found = check("<svg><mi></mi></svg>", 0, SLOTS, Some(&handlers())).unwrap_err();
        assert_eq!(found.span, (5, 9));
        assert_eq!(ok("<svg></svg><title>{label}</title>").len(), 1);
    }

    #[test]
    fn a_long_path_is_refused_without_recursing() {
        let long = format!("<p>{{book{}}}</p>", ".a".repeat(MAX_PATH + 1));
        assert_eq!(code(&long), "KS_VIEW");
        let fine = format!("<p>{{book{}}}</p>", ".a".repeat(MAX_PATH - 1));
        assert_eq!(ok(&fine).len(), 1);
    }
}

#[cfg(test)]
mod review {
    use super::*;

    const SLOTS: &[&str] = &["x"];

    fn code(source: &str) -> Option<&'static str> {
        check(
            source,
            0,
            SLOTS,
            Some(&Component {
                actions: vec![("go", vec![])],
                ..Component::default()
            }),
        )
        .err()
        .map(|r| r.code)
    }

    /// The same refusal from both checkers.
    fn both_refuse(source: &str) {
        assert_eq!(code(source), Some("KS_VIEW"), "{source}");
        let typed = typed(source, 0, SLOTS, None).err().map(|r| r.code);
        assert_eq!(typed, Some("KS_VIEW"), "typed {source}");
    }

    /// A typed view also accepts what a browser reads safely.
    #[test]
    fn a_typed_view_accepts_the_same_safe_markup() {
        for source in [
            "<textarea>a < {x} </b>{x} </ {x}</textarea><p>{x}</p>",
            "<title>{x} - {x}</title>",
            "<xmp><p>words</p></xmp><p>{x}</p>",
            "<noscript><p>words</p></noscript><p>{x}</p>",
            "<select><option>a</option></select><title>a < {x}</title>",
            "<noscript><img src=\"/pixel.gif\" alt=\"a > b\"> 1 < 2</noscript>{x}",
            "<svg><title>Close</title><style>a{fill:red}</style></svg><p>{x}</p>",
        ] {
            assert!(typed(source, 0, SLOTS, None).is_ok(), "{source}");
        }
        both_refuse("<k:if x><select></k:if><title><p></title>");
    }

    #[test]
    fn a_reference_cannot_complete_a_textarea_or_title_end_tag() {
        for name in ["textarea", "title", "TextArea", "TITLE"] {
            let lower = name.to_ascii_lowercase();
            // Every cut of `</name`: an empty or blank value completes it.
            for cut in 1..=lower.len() + 2 {
                let tail = &format!("</{name}")[..cut];
                let rest = &format!("</{lower}")[cut..];
                let source = format!("<{lower}>{tail}{{x}}{rest}><a href=\"{{x}}\">");
                both_refuse(&source);
            }
        }
        for source in [
            "<textarea></textarea{x}><a href=\"{x}\">y</a></textarea>",
            "<title></Title{x}>",
            "<textarea></textarea{x} >",
            "<textarea></textarea{x}/>",
        ] {
            both_refuse(source);
        }
        // Whitespace or `/` already ends the name, so the element is closed
        // for the checker and the browser alike.
        for source in [
            "<textarea></textarea {x}>",
            "<textarea></textarea\t{x}></textarea>",
            "<textarea></textarea/{x}>",
            "<textarea>a < {x} </b>{x} </ {x}</textarea><p>{x}</p>",
            "<title>{x} - {x}</title>",
        ] {
            assert_eq!(code(source), None, "{source}");
        }
    }

    #[test]
    fn every_raw_text_element_and_end_tag_reads_as_a_browser_does() {
        for name in ["xmp", "iframe", "noembed", "noframes", "noscript", "XMP"] {
            // The `</name>` in the attribute value closes the element.
            let source = format!("<{name}><p title=\"</{name}><a href={{x}}>\">");
            both_refuse(&source);
            let source = format!("<{name}><p title=\"{{x}}\"></{name}>");
            both_refuse(&source);
            let source = format!("<{name}><p>words</p></{name}><p>{{x}}</p>");
            assert_eq!(code(&source), None, "{source}");
        }
        for source in [
            "<noscript><img src=\"</noscript><i title='\" x{x}'>",
            "<noscript><style></noscript><p title=\"{x}\">",
            "<noscript><!--</noscript><p title=\"{x}\">",
            "<noscript><select></noscript><title></select><a href=\"{x}\">",
            "<select><template></select></template><title></select><a href=\"{x}\">",
            "<plaintext><p>{x}</p>",
            "<p>a</p a=\"><i title='\"><a href={x}>'>z</i>",
            "<p></p title='>'>",
            "<textarea></textarea a=\">\">{x}",
            "<select><title></select><a href=\"{x}\">q</a></title>",
            "<select><style><a></style></select>",
        ] {
            both_refuse(source);
        }
        assert_eq!(
            code("<select><option>a</option></select><title>a < {x}</title>"),
            None
        );
        assert_eq!(
            code("<noscript><img src=\"/pixel.gif\" alt=\"a > b\"> 1 < 2</noscript>{x}"),
            None
        );
    }

    #[test]
    fn foreign_elements_read_as_text_hold_no_markup() {
        for source in [
            "<svg><title><script>/*</title></svg>*/{x}</script>",
            "<svg><style><foreignObject><script></style></svg>{x}</script>",
            "<math><textarea><a></textarea></math>",
            "<svg><script><g></script></svg>",
        ] {
            both_refuse(source);
        }
        assert_eq!(
            code("<svg><title>Close</title><style>a{fill:red}</style></svg><p>{x}</p>"),
            None
        );
    }

    #[test]
    fn whitespace_quotes_and_slashes_cannot_hide_an_attribute() {
        for source in [
            "<a xlink:href=\"{x}\">",
            "<video poster=\"{x}\">",
            "<iframe srcdoc=\"{x}\">",
            "<meta content=\"0;url={x}\">",
            "<a ping=\"{x}\">",
            "<script src=\"{x}\"></script>",
            "<a data=\"{x}\">",
        ] {
            assert_eq!(code(source), Some("KS_VIEW"), "{source}");
        }
        assert_eq!(
            code("<a title = \"{x}\" data-k='{x}' aria-label=\"{x}\">"),
            None
        );
        // Spelling around a URL attribute never hides it: each is a Url slot.
        for source in [
            "<a href = \"{x}\">",
            "<a href=\n\"{x}\">",
            "<a href\t=\t'{x}'>",
            "<a title=a\"b href='{x}'>",
            "<a/href=\"{x}\">",
            "<A HREF=\"{x}\">",
        ] {
            let found = check(
                source,
                0,
                SLOTS,
                Some(&Component {
                    actions: vec![("go", vec![])],
                    ..Component::default()
                }),
            )
            .unwrap();
            assert!(
                matches!(&found[0].site, Site::Url(a, _) if a == "href"),
                "{source}"
            );
        }
    }

    #[test]
    fn raw_text_and_comment_forms_match_the_browser() {
        // `<script/>` still opens a script, so its body is not scanned.
        assert_eq!(code("<script/>var a={y};</script>"), None);
        assert_eq!(code("<script/>var a={x};</script>"), Some("KS_VIEW"));
        assert_eq!(code("<SCRIPT>{y}</SCRIPT >{x}"), None);
        // `--!>` ends a comment, so the href after it is real.
        for source in ["<!-- c --!><a href=\"{x}\">", "<!--> <a href=\"{x}\">"] {
            let found = check(
                source,
                0,
                SLOTS,
                Some(&Component {
                    actions: vec![("go", vec![])],
                    ..Component::default()
                }),
            )
            .unwrap();
            assert_eq!(found.len(), 1, "{source}");
        }
        assert_eq!(code("<!-- c --!><a href=\"x{x}\">"), Some("KS_VIEW"));
        assert_eq!(code("<!--> <a href=\"x{x}\">"), Some("KS_VIEW"));
        // Textarea and title hold slots but not markup.
        assert_eq!(code("<title>{x}</title>"), None);
        assert_eq!(code("<textarea><a href=\"{x}\"></textarea>"), None);
    }

    #[test]
    fn hostile_k_tags_stay_linear() {
        let start = std::time::Instant::now();
        let many = "<k:raw></k:raw>".repeat(60_000);
        assert!(typed(&many, 0, SLOTS, None).is_err());
        let quoted = format!("<k:if x>{}</k:if>", "\"\"".repeat(400_000));
        assert!(typed(&quoted, 0, SLOTS, None).is_ok());
        assert!(start.elapsed() < std::time::Duration::from_secs(5));
    }

    #[test]
    fn hostile_inputs_stay_linear_and_bounded() {
        let many = "<style></style>".repeat(40_000);
        let start = std::time::Instant::now();
        assert!(check(&many, 0, SLOTS, None).is_ok());
        assert!(start.elapsed() < std::time::Duration::from_secs(2));
        let name = "a".repeat(200);
        assert_eq!(code(&format!("<a {name}=\"{{x}}\">")), Some("KS_VIEW"));
        let big = "x".repeat(MAX_SOURCE + 1);
        assert_eq!(code(&big), Some("KS_VIEW"));
    }
}

#[cfg(test)]
mod limits {
    use super::*;

    #[test]
    fn the_number_of_references_is_bounded() {
        let many = "{x}".repeat(MAX_REFERENCES + 1);
        assert_eq!(check(&many, 0, &["x"], None).unwrap_err().code, "KS_VIEW");
        assert!(check(&"{x}".repeat(MAX_REFERENCES), 0, &["x"], None).is_ok());
    }
}
