//! Whether the layers of a document are always shown as in its default view. Page images
//! show that one, and it is what people sign.

use std::collections::{HashMap, HashSet};

use lopdf::{Dictionary, Document, Object, ObjectId};

use crate::PdfError;
use crate::active::{ENTRY, Work};

/// How deep an expression of layers may be.
const MAX_DEPTH: usize = 32;

/// The layers that are off in the default view.
pub(crate) struct Off {
    layers: HashSet<ObjectId>,
    /// Those that were asked for.
    known: HashMap<ObjectId, bool>,
    work: Work,
}

impl Off {
    /// Whether what belongs to this layer, or to these layers, is hidden.
    pub(crate) fn hides(&mut self, file: &Document, layer: ObjectId) -> Result<bool, PdfError> {
        if let Some(is_hidden) = self.known.get(&layer) {
            return Ok(*is_hidden);
        }
        let membership = file.get_dictionary(layer).ok();
        let membership = membership.filter(|dict| name(file, dict, b"Type") == Some(b"OCMD"));
        let is_hidden = match membership {
            Some(membership) => !is_shown((file, &self.work), membership, &self.layers),
            None => self.layers.contains(&layer),
        };
        self.work.check()?;
        self.known.insert(layer, is_hidden);
        Ok(is_hidden)
    }
}

/// Refuses a document that can show other layers without anybody switching one: a second
/// view that differs, states that depend on printing, on the zoom or on the reader, and
/// rules that hayro doesn't follow.
pub(crate) fn check(file: &Document) -> Result<Off, PdfError> {
    let work = Work::new();
    let layers = check_layers((file, &work));
    work.check()?;
    let known = HashMap::new();
    layers.map(|layers| Off {
        layers,
        known,
        work,
    })
}

/// The file, and how much of it may still be looked at.
type Source<'a> = (&'a Document, &'a Work);

/// Returns the layers that are off.
fn check_layers(source: Source<'_>) -> Result<HashSet<ObjectId>, PdfError> {
    let (file, _) = source;
    let refused = Err(PdfError::LayersNotSupported);
    let catalog = file.catalog().map_err(|_| PdfError::CannotRewrite)?;
    let properties = dict(file, catalog, b"OCProperties");
    let default = properties.and_then(|properties| dict(file, properties, b"D"));
    let off = match (properties, default) {
        (Some(properties), Some(default)) => {
            let off = switched_off(source, properties, default, &HashSet::new());
            let views = list(source, properties, b"Configs").iter();
            let views: Vec<&Dictionary> = views.filter_map(|view| as_dict(file, view)).collect();
            let is_default =
                |view: &&Dictionary| switched_off(source, properties, view, &off) == off;
            if !views.iter().all(is_default) {
                return refused;
            }
            let mut all = views.into_iter().chain([default]);
            if all.any(|view| has_automatic_states(source, properties, view, &off)) {
                return refused;
            }
            // A layer for another purpose, such as design, is shown even if it is off.
            let layers = || off.iter().filter_map(|id| file.get_dictionary(*id).ok());
            let is_other = !off.is_empty() && !is_for_viewing(source, default);
            if is_other || !layers().all(|layer| is_for_viewing(source, layer)) {
                return refused;
            }
            off
        }
        _ => HashSet::new(),
    };

    let mut pending: Vec<&Object> = file.objects.values().collect();
    while let Some(object) = pending.pop() {
        let dict = match object {
            Object::Array(items) => {
                pending.extend(items);
                continue;
            }
            Object::Dictionary(dict) => dict,
            Object::Stream(stream) => &stream.dict,
            _ => continue,
        };
        if name(file, dict, b"Type") == Some(b"OCMD") && dict.has(b"VE") {
            let rule = dict.get(b"VE").ok();
            let shown = rule.and_then(|rule| is_true(source, rule, &off, MAX_DEPTH));
            if shown != Some(is_shown(source, dict, &off)) {
                return refused;
            }
        }
        pending.extend(dict.iter().map(|(_, value)| value));
    }
    Ok(off)
}

fn as_dict<'a>(file: &'a Document, object: &'a Object) -> Option<&'a Dictionary> {
    file.dereference(object).ok()?.1.as_dict().ok()
}

fn dict<'a>(file: &'a Document, holder: &'a Dictionary, key: &[u8]) -> Option<&'a Dictionary> {
    as_dict(file, holder.get(key).ok()?)
}

fn list<'a>((file, work): Source<'a>, holder: &'a Dictionary, key: &[u8]) -> &'a [Object] {
    let list = holder.get_deref(key, file).and_then(Object::as_array);
    // Many layers and views can share a long list.
    let list = list
        .ok()
        .filter(|list| work.spend(list.len().saturating_mul(ENTRY)));
    list.map(Vec::as_slice).unwrap_or_default()
}

fn name<'a>(file: &'a Document, holder: &'a Dictionary, key: &[u8]) -> Option<&'a [u8]> {
    holder.get_deref(key, file).and_then(Object::as_name).ok()
}

/// A name, or the names in a list.
fn names<'a>(source: Source<'a>, holder: &'a Dictionary, key: &[u8]) -> Vec<&'a [u8]> {
    let (file, _) = source;
    let one = name(file, holder, key);
    let more = list(source, holder, key).iter();
    let more = more.filter_map(|item| file.dereference(item).ok()?.1.as_name().ok());
    one.into_iter().chain(more).collect()
}

fn ids<'a>(
    source: Source<'a>,
    holder: &'a Dictionary,
    key: &[u8],
) -> impl Iterator<Item = ObjectId> + 'a {
    let items = list(source, holder, key).iter();
    items.filter_map(|item| item.as_reference().ok())
}

/// The layers that a view switches off, as hayro reads it. `unchanged` are those that are
/// off if the view starts with the present states.
fn switched_off(
    source: Source<'_>,
    properties: &Dictionary,
    view: &Dictionary,
    unchanged: &HashSet<ObjectId>,
) -> HashSet<ObjectId> {
    let (file, work) = source;
    if !work.spend(unchanged.len().saturating_mul(ENTRY)) {
        return HashSet::new();
    }
    let mut off = match name(file, view, b"BaseState") {
        Some(b"OFF") => ids(source, properties, b"OCGs").collect(),
        Some(b"Unchanged") => unchanged.clone(),
        _ => HashSet::new(),
    };
    for id in ids(source, view, b"ON") {
        off.remove(&id);
    }
    off.extend(ids(source, view, b"OFF"));
    off
}

/// Whether the usage of a layer changes its state. That needs both the usage in the layer
/// and a rule of the view that applies it.
fn has_automatic_states(
    source: Source<'_>,
    properties: &Dictionary,
    view: &Dictionary,
    off: &HashSet<ObjectId>,
) -> bool {
    let (file, work) = source;
    let rules = list(source, view, b"AS").iter();
    rules.filter_map(|rule| as_dict(file, rule)).any(|rule| {
        let categories = names(source, rule, b"Category");
        // Without an explicit list, the rule applies to every group.
        let groups = if rule.has(b"OCGs") { rule } else { properties };
        ids(source, groups, b"OCGs").any(|id| {
            if !work.spend(categories.len().saturating_mul(ENTRY)) {
                return false;
            }
            let layer = file.get_dictionary(id).ok();
            let usage = layer.and_then(|layer| dict(file, layer, b"Usage"));
            usage.is_some_and(|usage| {
                let is_off = off.contains(&id);
                let mut categories = categories.iter();
                categories.any(|category| is_changed(file, usage, category, is_off))
            })
        })
    })
}

fn is_changed(file: &Document, usage: &Dictionary, category: &[u8], is_off: bool) -> bool {
    let key: &[u8] = match category {
        b"View" => b"ViewState",
        b"Print" => b"PrintState",
        b"Export" => b"ExportState",
        // They say who made the layer or what is on it, and switch nothing.
        b"CreatorInfo" | b"PageElement" => return false,
        // The zoom, the language and the reader can't be known.
        _ => return usage.has(category),
    };
    let state = dict(file, usage, category).and_then(|usage| name(file, usage, key));
    state.is_some_and(|state| (state == b"OFF") != is_off)
}

fn is_for_viewing(source: Source<'_>, holder: &Dictionary) -> bool {
    let intents = names(source, holder, b"Intent");
    intents.is_empty() || intents.iter().any(|name| matches!(*name, b"View" | b"All"))
}

/// Whether what belongs to these layers is shown, by the older rule that hayro follows.
fn is_shown(source: Source<'_>, membership: &Dictionary, off: &HashSet<ObjectId>) -> bool {
    let (file, _) = source;
    let mut layers: Vec<ObjectId> = ids(source, membership, b"OCGs").collect();
    if layers.is_empty() && list(source, membership, b"OCGs").is_empty() {
        layers.extend(membership.get(b"OCGs").and_then(Object::as_reference).ok());
    }
    let mut layers = layers.iter().map(|id| !off.contains(id));
    layers.len() == 0
        || match name(file, membership, b"P") {
            Some(b"AllOn") => layers.all(|on| on),
            Some(b"AnyOff") => layers.any(|on| !on),
            Some(b"AllOff") => layers.all(|on| !on),
            _ => layers.any(|on| on),
        }
}

/// The value of an expression, or `None` if it is damaged or too deep.
fn is_true(
    source: Source<'_>,
    rule: &Object,
    off: &HashSet<ObjectId>,
    depth: usize,
) -> Option<bool> {
    let (file, work) = source;
    work.spend(ENTRY).then_some(())?;
    let (id, object) = file.dereference(rule).ok()?;
    let Object::Array(items) = object else {
        return id
            .filter(|_| object.as_dict().is_ok())
            .map(|id| !off.contains(&id));
    };
    let depth = depth.checked_sub(1)?;
    let (operator, rules) = items.split_first()?;
    let values: Option<Vec<bool>> = rules
        .iter()
        .map(|rule| is_true(source, rule, off, depth))
        .collect();
    let values = values?;
    match (operator.as_name().ok()?, values.as_slice()) {
        (b"Not", [value]) => Some(!value),
        (b"And", [_, ..]) => Some(values.iter().all(|value| *value)),
        (b"Or", [_, ..]) => Some(values.iter().any(|value| *value)),
        _ => None,
    }
}
