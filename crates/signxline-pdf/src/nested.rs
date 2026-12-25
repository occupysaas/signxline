//! What content that is drawn by other content leaves behind: forms, the glyphs of Type 3
//! fonts, patterns and the forms of soft masks. The operators around the content of a page
//! end what the page leaves, but they can't end that.

use std::collections::HashSet;

use hayro_syntax::content::UntypedIter;
use hayro_syntax::object::{self as syntax, Dict, Name, ObjectIdentifier, Stream};
use hayro_syntax::page::Resources;

use crate::PdfError;
use crate::active::{Look, Work};
use crate::rewrite::require;

/// How many bytes all nested content may have when it is decoded.
const MAX_NESTED: usize = 1024 * 1024 * 1024;

/// The work of looking a name up.
const LOOK_UP: usize = 16;

/// How content names other content.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Use {
    Object,
    Font,
    Pattern,
    State,
}

/// Which resources these are: where their dictionaries are written.
type Place = [*const u8; 4];

fn place(resources: &Resources<'_>) -> Place {
    [
        resources.x_objects.data().as_ptr(),
        resources.fonts.data().as_ptr(),
        resources.patterns.data().as_ptr(),
        resources.ext_g_states.data().as_ptr(),
    ]
}

/// Follows the content of pages to all content that it uses, and looks at each once.
///
/// Viewers don't agree on where to look for a name that content doesn't have itself: in the
/// resources of the page, or of everything around it. So such a name is looked up in all
/// resources that were met. It can refuse too much only if that finds bad content.
pub(crate) struct Nested<'a> {
    /// Streams that were looked at. One without resources uses those of its user, and can
    /// mean something else with others.
    seen: HashSet<(ObjectIdentifier, Option<Place>)>,
    fonts: HashSet<(*const u8, Place)>,
    /// Objects that lead to no content, such as images and most fonts.
    leaves: HashSet<ObjectIdentifier>,
    /// Names that may mean something in other resources, and the resources that were met.
    open_names: HashSet<(Use, Vec<u8>)>,
    met: Vec<Resources<'a>>,
    /// Those of fonts, which are met later: fonts can lead to each other without end.
    waiting: Vec<Resources<'a>>,
    places: HashSet<Place>,
    size: usize,
    work: Work,
}

/// Content that is still to be looked at.
struct Content<'a> {
    stream: Stream<'a>,
    /// Those that apply in it, and whether every viewer takes them.
    resources: Resources<'a>,
    is_certain: bool,
}

type Pending<'a> = Vec<Content<'a>>;

impl<'a> Nested<'a> {
    pub(crate) fn new() -> Self {
        Nested {
            seen: HashSet::new(),
            fonts: HashSet::new(),
            leaves: HashSet::new(),
            open_names: HashSet::new(),
            met: Vec::new(),
            waiting: Vec::new(),
            places: HashSet::new(),
            size: 0,
            work: Work::new(),
        }
    }

    /// Refuses the content of a page if something in it can change how later content is
    /// drawn. The content itself isn't checked.
    pub(crate) fn check_page(
        &mut self,
        content: &[u8],
        resources: &Resources<'a>,
    ) -> Result<(), PdfError> {
        let mut pending = Vec::new();
        self.meet(resources, &mut pending);
        for (kind, name) in names(content) {
            self.look_up(kind, &name, resources, &mut pending);
        }
        self.check(pending)
    }

    /// The same for a form that a page draws, with the form itself.
    pub(crate) fn check_form(
        &mut self,
        form: Stream<'a>,
        resources: &Resources<'a>,
    ) -> Result<(), PdfError> {
        let mut pending = Vec::new();
        self.meet(resources, &mut pending);
        self.visit(form, resources, true, &mut pending);
        self.check(pending)
    }

    fn check(&mut self, mut pending: Pending<'a>) -> Result<(), PdfError> {
        loop {
            while let Some(resources) = self.waiting.pop() {
                self.meet(&resources, &mut pending);
            }
            let Some(nested) = pending.pop() else {
                break;
            };
            // hayro shows nothing of it, but another viewer can show a part.
            let content = nested.stream.decoded_data();
            let content = content.map_err(|_| PdfError::CannotRewrite)?;
            self.size = self.size.saturating_add(content.len());
            if self.size > MAX_NESTED {
                return Err(PdfError::TooComplex);
            }
            require(leaves_nothing(&content))?;
            self.meet(&nested.resources, &mut pending);
            for (kind, name) in names(&content) {
                let is_found = self.look_up(kind, &name, &nested.resources, &mut pending);
                if !(is_found && nested.is_certain) {
                    self.look_everywhere(kind, name, &mut pending);
                }
            }
        }
        self.work.check()
    }

    /// Looks at what a name means in these resources, if they have it.
    fn look_up(
        &mut self,
        kind: Use,
        name: &[u8],
        resources: &Resources<'a>,
        pending: &mut Pending<'a>,
    ) -> bool {
        let holder = match kind {
            Use::Object => &resources.x_objects,
            Use::Font => &resources.fonts,
            Use::Pattern => &resources.patterns,
            Use::State => &resources.ext_g_states,
        };
        let is_found = holder.contains_key(name);
        if is_found {
            self.open(kind, holder, name, resources, pending);
        }
        is_found
    }

    /// Looks a name up in all resources, also in those that are met later.
    fn look_everywhere(&mut self, kind: Use, name: Vec<u8>, pending: &mut Pending<'a>) {
        if self.open_names.contains(&(kind, name.clone())) || !self.work.spend(name.len()) {
            return;
        }
        for at in 0..self.met.len() {
            if !self.work.spend(LOOK_UP) {
                return;
            }
            let resources = self.met[at].clone();
            self.look_up(kind, &name, &resources, pending);
        }
        self.open_names.insert((kind, name));
    }

    fn meet(&mut self, resources: &Resources<'a>, pending: &mut Pending<'a>) {
        if !self.places.insert(place(resources)) {
            return;
        }
        self.met.push(resources.clone());
        if !self
            .work
            .spend(self.open_names.len().saturating_mul(LOOK_UP))
        {
            return;
        }
        let names: Vec<_> = self.open_names.iter().cloned().collect();
        for (kind, name) in names {
            self.look_up(kind, &name, resources, pending);
        }
    }

    /// Looks at an entry of a dictionary that is used in this way.
    fn open(
        &mut self,
        kind: Use,
        holder: &Dict<'a>,
        key: &[u8],
        resources: &Resources<'a>,
        pending: &mut Pending<'a>,
    ) {
        let id = holder.get_ref(key).map(ObjectIdentifier::from);
        if id.is_some_and(|id| self.leaves.contains(&id)) {
            return;
        }
        let Some(object) = holder.get::<syntax::Object<'a>>(key) else {
            return;
        };
        let dict = match &object {
            syntax::Object::Stream(stream) => stream.dict(),
            syntax::Object::Dict(dict) => dict,
            _ => return,
        };
        if !self.work.spend(dict.data().len()) {
            return;
        }
        let leads_on = match kind {
            Use::Object => dict.name("Subtype").as_deref() != Some(b"Image"),
            Use::Font => dict.name("Subtype").as_deref() == Some(b"Type3"),
            Use::Pattern => matches!(object, syntax::Object::Stream(_)) || dict.has("ExtGState"),
            Use::State => dict.has("SMask") || dict.has("Font"),
        };
        if !leads_on {
            self.leaves.extend(id);
            return;
        }
        match (kind, object) {
            (Use::Font, syntax::Object::Dict(font)) => self.font(&font, resources, pending),
            (Use::State, syntax::Object::Dict(state)) => self.state(&state, resources, pending),
            (Use::Pattern, syntax::Object::Dict(pattern)) => {
                self.open(Use::State, &pattern, b"ExtGState", resources, pending);
            }
            (Use::Object | Use::Pattern, syntax::Object::Stream(stream)) => {
                self.visit(stream, resources, true, pending);
            }
            _ => {}
        }
    }

    fn state(&mut self, state: &Dict<'a>, resources: &Resources<'a>, pending: &mut Pending<'a>) {
        if let Some(form) = state
            .get::<Dict<'a>>("SMask")
            .and_then(|mask| mask.get::<Stream<'a>>("G"))
        {
            self.visit(form, resources, true, pending);
        }
        let font = state.get::<syntax::Array<'a>>("Font");
        if let Some(font) = font.and_then(|font| font.iter::<Dict<'a>>().next()) {
            self.font(&font, resources, pending);
        }
    }

    /// All glyphs, since it takes the encoding to know which ones a text shows. The standard
    /// has the resources only in the font, but hayro takes those of a glyph.
    fn font(&mut self, font: &Dict<'a>, resources: &Resources<'a>, pending: &mut Pending<'a>) {
        let is_new = self.fonts.insert((font.data().as_ptr(), place(resources)));
        if !is_new || !self.work.spend(font.data().len()) {
            return;
        }
        let own = font.get::<Dict<'a>>("Resources").map(Resources::new);
        let resources = own.as_ref().unwrap_or(resources);
        self.waiting.push(resources.clone());
        let Some(glyphs) = font.get::<Dict<'a>>("CharProcs") else {
            return;
        };
        for name in glyphs.keys() {
            if let Some(glyph) = glyphs.get::<Stream<'a>>(&*name) {
                self.visit(glyph, resources, false, pending);
            }
        }
    }

    fn visit(
        &mut self,
        stream: Stream<'a>,
        resources: &Resources<'a>,
        is_certain: bool,
        pending: &mut Pending<'a>,
    ) {
        let own = stream.dict().get::<Dict<'a>>("Resources");
        let used = own.is_none().then(|| place(resources));
        let size = stream.dict().data().len() + own.as_ref().map_or(0, |own| own.data().len());
        if self.work.spend(size) && self.seen.insert((stream.obj_id(), used)) {
            pending.push(Content {
                is_certain: is_certain && own.is_some(),
                resources: own.map_or_else(|| resources.clone(), Resources::new),
                stream,
            });
        }
    }
}

/// The names of other content.
fn names(content: &[u8]) -> HashSet<(Use, Vec<u8>)> {
    let mut names: HashSet<(Use, Name<'_>)> = HashSet::new();
    let mut operators = UntypedIter::new(content);
    while let Some(instruction) = operators.next() {
        let operator: &[u8] = instruction.operator;
        let kind = match operator {
            b"Do" => Use::Object,
            b"Tf" => Use::Font,
            b"gs" => Use::State,
            b"scn" | b"SCN" | b"sc" | b"SC" => Use::Pattern,
            _ => continue,
        };
        let operands = instruction.operands();
        names.extend(operands.filter_map(|operand| match operand {
            syntax::Object::Name(name) => Some((kind, name.clone())),
            _ => None,
        }));
    }
    let names = names.into_iter();
    names.map(|(kind, name)| (kind, name.to_vec())).collect()
}

/// Whether content that is drawn by other content ends as it began. Viewers don't agree on
/// what happens if it takes back a state that its user saved, or leaves something open:
/// marked content, a text, or a clip that waits for the end of a path.
fn leaves_nothing(content: &[u8]) -> bool {
    let (mut depth, mut marks, mut in_text, mut waits) = (0_usize, 0_usize, false, false);
    let mut operators = UntypedIter::new(content);
    while let Some(instruction) = operators.next() {
        let operator: &[u8] = instruction.operator;
        match operator {
            b"q" => depth += 1,
            b"Q" => match depth.checked_sub(1) {
                Some(left) => depth = left,
                None => return false,
            },
            b"BMC" | b"BDC" => marks += 1,
            b"EMC" => marks = marks.saturating_sub(1),
            b"BT" => in_text = true,
            b"ET" => in_text = false,
            b"W" | b"W*" => waits = true,
            b"f" | b"F" | b"f*" | b"B" | b"B*" | b"b" | b"b*" | b"S" | b"s" | b"n" => {
                waits = false;
            }
            _ => {}
        }
    }
    marks == 0 && !in_text && !waits
}
