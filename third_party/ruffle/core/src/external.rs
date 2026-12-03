use crate::avm1::Value as Avm1Value;
use crate::avm1::{Activation as Avm1Activation, ActivationIdentifier as Avm1ActivationIdentifier};
use crate::avm1::{ArrayBuilder as Avm1ArrayBuilder, Error as Avm1Error, Object as Avm1Object};
use crate::avm2::activation::Activation as Avm2Activation;
use crate::avm2::error::Error as Avm2Error;
use crate::avm2::object::{
    ArrayObject as Avm2ArrayObject, FunctionObject as Avm2FunctionObject,
    ScriptObject as Avm2ScriptObject, TObject as _,
};
use crate::avm2::{Avm2, FunctionArgs, Value as Avm2Value};
use crate::context::UpdateContext;
use crate::display_object::TDisplayObject as _;
use crate::string::AvmString;
use gc_arena::Collect;
use std::borrow::Cow;
use std::collections::BTreeMap;
use std::rc::Rc;

/// An intermediate format of representing shared data between ActionScript and elsewhere.
///
/// Regardless of the capabilities of both sides, all data will be translated to this potentially
/// lossy format. Any recursion or additional metadata in ActionScript will not be translated.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Undefined,
    Null,
    Bool(bool),
    Number(f64),
    String(String),
    Object(BTreeMap<String, Value>),
    List(Vec<Value>),
}

impl From<AvmString<'_>> for Value {
    fn from(string: AvmString<'_>) -> Self {
        Value::String(string.to_string())
    }
}

impl From<String> for Value {
    fn from(string: String) -> Self {
        Value::String(string)
    }
}

impl From<&'static str> for Value {
    fn from(string: &'static str) -> Self {
        Value::String(string.into())
    }
}

impl From<bool> for Value {
    fn from(value: bool) -> Self {
        Value::Bool(value)
    }
}

impl From<f64> for Value {
    fn from(value: f64) -> Self {
        Value::Number(value)
    }
}

impl From<f32> for Value {
    fn from(value: f32) -> Self {
        Value::Number(f64::from(value))
    }
}

impl From<u8> for Value {
    fn from(value: u8) -> Self {
        Value::Number(f64::from(value))
    }
}

impl From<i16> for Value {
    fn from(value: i16) -> Self {
        Value::Number(f64::from(value))
    }
}

impl From<u16> for Value {
    fn from(value: u16) -> Self {
        Value::Number(f64::from(value))
    }
}

impl From<i32> for Value {
    fn from(value: i32) -> Self {
        Value::Number(f64::from(value))
    }
}

impl From<i64> for Value {
    fn from(value: i64) -> Self {
        Value::Number(value as f64)
    }
}

impl From<u32> for Value {
    fn from(value: u32) -> Self {
        Value::Number(f64::from(value))
    }
}

impl From<usize> for Value {
    fn from(value: usize) -> Self {
        Value::Number(value as f64)
    }
}

impl From<BTreeMap<String, Value>> for Value {
    fn from(value: BTreeMap<String, Value>) -> Self {
        Value::Object(value)
    }
}

impl From<Vec<Value>> for Value {
    fn from(value: Vec<Value>) -> Self {
        Value::List(value)
    }
}

impl Value {
    pub fn from_avm1<'gc>(
        activation: &mut Avm1Activation<'_, 'gc>,
        value: Avm1Value<'gc>,
    ) -> Result<Value, Avm1Error<'gc>> {
        Ok(match value {
            Avm1Value::Undefined => Value::Undefined,
            Avm1Value::Null => Value::Null,
            Avm1Value::Bool(value) => value.into(),
            Avm1Value::Number(value) => value.into(),
            Avm1Value::String(value) => Value::String(value.to_string()),
            Avm1Value::MovieClip(_) => Value::Null,
            Avm1Value::Object(object) if object.is_native_array() => {
                let length = object.length(activation)?;
                let values: Result<Vec<_>, Avm1Error<'gc>> = (0..length)
                    .map(|i| {
                        let element = object.get_element(activation, i);
                        Value::from_avm1(activation, element)
                    })
                    .collect();
                Value::List(values?)
            }
            Avm1Value::Object(object) => {
                let keys = object.get_keys(activation, false);
                let mut values = BTreeMap::new();
                for key in keys {
                    let value = object.get(key, activation)?;
                    values.insert(key.to_string(), Value::from_avm1(activation, value)?);
                }
                Value::Object(values)
            }
        })
    }

    pub fn into_avm1<'gc>(self, activation: &mut Avm1Activation<'_, 'gc>) -> Avm1Value<'gc> {
        self.into_avm1_with(activation, true)
    }

    /// The value as Scaleform's Invoke and SetVariable hand it to a movie,
    /// with every string kept as it is. Flash Player's ExternalInterface
    /// turns a blank string into "null" for movies before SWF 9, and
    /// [`Value::into_avm1`] copies that. Scaleform has no such rule, so a
    /// game that clears a text line by sending "" or " " would otherwise
    /// print "null" in it. (OpenHero patch.)
    pub fn into_avm1_direct<'gc>(
        self,
        activation: &mut Avm1Activation<'_, 'gc>,
    ) -> Avm1Value<'gc> {
        self.into_avm1_with(activation, false)
    }

    fn into_avm1_with<'gc>(
        self,
        activation: &mut Avm1Activation<'_, 'gc>,
        blank_is_null: bool,
    ) -> Avm1Value<'gc> {
        match self {
            Value::Undefined => Avm1Value::Undefined,
            Value::Null => Avm1Value::Null,
            Value::Bool(value) => Avm1Value::Bool(value),
            Value::Number(value) => Avm1Value::Number(value),
            Value::String(value) => {
                let value = if blank_is_null
                    && activation.swf_version() < 9
                    && value.trim().is_empty()
                {
                    Cow::Borrowed("null")
                } else {
                    Cow::Owned(value)
                };

                Avm1Value::String(AvmString::new_utf8(activation.gc(), value))
            }
            Value::Object(values) => {
                let object = Avm1Object::new(
                    &activation.context.strings,
                    Some(activation.prototypes().object),
                );
                for (key, value) in values {
                    let key = AvmString::new_utf8(activation.gc(), key);
                    let _ = object.set(key, value.into_avm1_with(activation, blank_is_null), activation);
                }
                object.into()
            }
            Value::List(values) => Avm1ArrayBuilder::new(activation)
                .with(
                    values
                        .iter()
                        .map(|value| value.to_owned().into_avm1_with(activation, blank_is_null)),
                )
                .into(),
        }
    }

    pub fn from_avm2<'gc>(
        activation: &mut Avm2Activation<'_, 'gc>,
        value: Avm2Value<'gc>,
    ) -> Result<Value, Avm2Error<'gc>> {
        Ok(match value {
            Avm2Value::Undefined => Value::Undefined,
            Avm2Value::Null => Value::Null,
            Avm2Value::Bool(value) => value.into(),
            Avm2Value::Number(value) => value.into(),
            Avm2Value::Integer(value) => value.into(),
            Avm2Value::String(value) => Value::String(value.to_string()),
            Avm2Value::Object(obj) => {
                if let Some(array) = obj.as_array_storage() {
                    let length = array.length();
                    let values = (0..length)
                        .map(|i| {
                            // FIXME - is this right?
                            let element = array.get(i).unwrap_or(Avm2Value::Null);
                            Value::from_avm2(activation, element)
                        })
                        .collect::<Result<Vec<Value>, Avm2Error>>()?;
                    Value::List(values)
                } else if obj.as_script_object().is_some() {
                    let mut values = BTreeMap::new();

                    let mut last_index = obj.get_next_enumerant(0, activation)?;
                    while last_index != 0 {
                        let name = obj
                            .get_enumerant_name(last_index, activation)?
                            .coerce_to_string(activation)?;
                        let value = obj.get_enumerant_value(last_index, activation)?;

                        values.insert(name.to_string(), Value::from_avm2(activation, value)?);

                        last_index = obj.get_next_enumerant(last_index, activation)?;
                    }

                    Value::Object(values)
                } else {
                    tracing::warn!("from_avm2 needs to be implemented for Avm2Value::Object");
                    Value::Null
                }
            }
        })
    }

    pub fn into_avm2<'gc>(self, context: &mut UpdateContext<'gc>) -> Avm2Value<'gc> {
        match self {
            Value::Undefined => Avm2Value::Undefined,
            Value::Null => Avm2Value::Null,
            Value::Bool(value) => Avm2Value::Bool(value),
            Value::Number(value) => Avm2Value::Number(value),
            Value::String(value) => Avm2Value::String(AvmString::new_utf8(context.gc(), value)),
            Value::Object(values) => {
                let obj = Avm2ScriptObject::new_object(context);

                for (key, value) in values.into_iter() {
                    let key = AvmString::new_utf8(context.gc(), key);
                    let value = value.into_avm2(context);
                    obj.set_dynamic_property(key, value, context.gc());
                }
                Avm2Value::Object(obj)
            }
            Value::List(values) => {
                let storage = values
                    .iter()
                    .map(|value| value.to_owned().into_avm2(context))
                    .collect();

                Avm2ArrayObject::from_storage(context, storage).into()
            }
        }
    }
}

#[derive(Collect, Clone)]
#[collect(no_drop)]
pub enum Callback<'gc> {
    Avm1 {
        this: Avm1Value<'gc>,
        method: Avm1Object<'gc>,
    },
    Avm2 {
        method: Avm2FunctionObject<'gc>,
    },
}

impl<'gc> Callback<'gc> {
    pub fn call(
        &self,
        context: &mut UpdateContext<'gc>,
        name: &str,
        args: impl IntoIterator<Item = Value>,
    ) -> Value {
        match self {
            Callback::Avm1 { this, method } => {
                if let Some(base_clip) = context.stage.root_clip() {
                    let mut activation = Avm1Activation::from_nothing(
                        context,
                        Avm1ActivationIdentifier::root("[ExternalInterface]"),
                        base_clip,
                    );
                    let args: Vec<Avm1Value> = args
                        .into_iter()
                        .map(|v| v.into_avm1(&mut activation))
                        .collect();
                    let name = AvmString::new_utf8(activation.gc(), name);
                    if let Ok(result) = method
                        .call(name, &mut activation, *this, &args)
                        .and_then(|value| Value::from_avm1(&mut activation, value))
                    {
                        return result;
                    }
                }
                Value::Null
            }
            Callback::Avm2 { method } => {
                let domain = context
                    .library
                    .library_for_movie(*context.root_swf)
                    .unwrap()
                    .avm2_domain();
                let mut activation = Avm2Activation::from_domain(context, domain);
                let args: Vec<Avm2Value> = args
                    .into_iter()
                    .map(|v| v.into_avm2(activation.context))
                    .collect();

                let result = method.call(
                    &mut activation,
                    Avm2Value::Null,
                    FunctionArgs::from_slice(&args),
                );
                match result.and_then(|value| Value::from_avm2(&mut activation, value)) {
                    Ok(result) => result,
                    Err(err) => {
                        Avm2::uncaught_error(
                            &mut activation,
                            None, // TODO do we need to set this?
                            err,
                            "Error in AVM2 external interface callback",
                        );
                        Value::Null
                    }
                }
            }
        }
    }
}

pub trait FsCommandProvider {
    fn on_fs_command(&self, command: &str, args: &str) -> bool;
}

pub struct NullFsCommandProvider;

impl FsCommandProvider for NullFsCommandProvider {
    fn on_fs_command(&self, _command: &str, _args: &str) -> bool {
        false
    }
}

pub trait ExternalInterfaceProvider {
    fn call_method(&self, context: &mut UpdateContext<'_>, name: &str, args: &[Value]) -> Value;

    fn on_callback_available(&self, name: &str);

    fn get_id(&self) -> Option<String>;
}

pub struct NullExternalInterfaceProvider;

#[derive(Collect)]
#[collect(no_drop)]
pub struct ExternalInterface<'gc> {
    #[collect(require_static)]
    provider: Option<Rc<dyn ExternalInterfaceProvider>>,
    callbacks: BTreeMap<String, Callback<'gc>>,
    #[collect(require_static)]
    fs_commands: Box<dyn FsCommandProvider>,
}

impl<'gc> ExternalInterface<'gc> {
    pub fn new(
        provider: Option<Box<dyn ExternalInterfaceProvider>>,
        fs_commands: Box<dyn FsCommandProvider>,
    ) -> Self {
        Self {
            provider: provider.map(Rc::from),
            callbacks: Default::default(),
            fs_commands,
        }
    }

    pub fn set_provider(&mut self, provider: Option<Box<dyn ExternalInterfaceProvider>>) {
        self.provider = provider.map(Rc::from);
    }

    pub fn add_callback(&mut self, name: String, callback: Callback<'gc>) {
        self.callbacks.insert(name.clone(), callback);
        if let Some(provider) = &self.provider {
            provider.on_callback_available(&name);
        }
    }

    pub fn remove_callback(&mut self, name: String) {
        self.callbacks.remove(&name);
    }

    pub fn get_callback(&self, name: &str) -> Option<Callback<'gc>> {
        self.callbacks.get(name).cloned()
    }

    pub fn call_method(context: &mut UpdateContext<'gc>, name: &str, args: &[Value]) -> Value {
        let provider = context.external_interface.provider.clone();
        if let Some(provider) = &provider {
            provider.call_method(context, name, args)
        } else {
            Value::Undefined
        }
    }

    pub fn available(&self) -> bool {
        self.provider.is_some()
    }

    pub fn get_id(&self) -> Option<String> {
        self.provider.as_ref().and_then(|p| p.get_id())
    }

    pub fn invoke_fs_command(&self, command: &str, args: &str) -> bool {
        self.fs_commands.on_fs_command(command, args)
    }
}

/// Walk a dotted path from `_global` (or `_root` when the path starts with
/// `_root`) to an AVM1 object. Used by hosts that drive a movie's own
/// ActionScript, the way Scaleform's Invoke and SetVariable do.
fn avm1_object_at_path<'gc>(
    activation: &mut Avm1Activation<'_, 'gc>,
    path: &str,
) -> Option<Avm1Object<'gc>> {
    let mut parts = path.split('.').filter(|p| !p.is_empty());
    let mut object = match parts.clone().next() {
        Some("_root") => {
            parts.next();
            let root = activation.context.stage.root_clip()?;
            root.object1()?
        }
        Some("_global") => {
            parts.next();
            activation.global_object()
        }
        _ => activation.global_object(),
    };
    for part in parts {
        let name = AvmString::new_utf8(activation.gc(), part);
        object = object.get(name, activation).ok()?.as_object(activation)?;
    }
    Some(object)
}

/// Call `method` on the object at `path` with `args`, as the game's code
/// would. Returns `None` when the object is not there.
pub fn call_avm1_path(
    context: &mut UpdateContext<'_>,
    path: &str,
    method: &str,
    args: Vec<Value>,
) -> Option<Value> {
    let base_clip = context.stage.root_clip()?;
    let mut activation = Avm1Activation::from_nothing(
        context,
        Avm1ActivationIdentifier::root("[HostInvoke]"),
        base_clip,
    );
    let object = avm1_object_at_path(&mut activation, path)?;
    let args: Vec<Avm1Value> = args
        .into_iter()
        .map(|v| v.into_avm1_direct(&mut activation))
        .collect();
    let name = AvmString::new_utf8(activation.gc(), method);
    let result = object
        .call_method(
            name,
            &args,
            &mut activation,
            crate::avm1::ExecutionReason::Special,
        )
        .ok()?;
    Value::from_avm1(&mut activation, result).ok()
}

/// Set `name` on the object at `path`, running any `watch` handlers the
/// movie put on it, as Scaleform's SetVariable does.
pub fn set_avm1_path(
    context: &mut UpdateContext<'_>,
    path: &str,
    name: &str,
    value: Value,
) -> bool {
    let Some(base_clip) = context.stage.root_clip() else {
        return false;
    };
    let mut activation = Avm1Activation::from_nothing(
        context,
        Avm1ActivationIdentifier::root("[HostSetVariable]"),
        base_clip,
    );
    let Some(object) = avm1_object_at_path(&mut activation, path) else {
        return false;
    };
    let value = value.into_avm1_direct(&mut activation);
    let name = AvmString::new_utf8(activation.gc(), name);
    object.set(name, value, &mut activation).is_ok()
}

/// One line per display object under `_root`, down to `max_depth` levels:
/// name, position, world bounds in pixels and visibility. A debugging aid for
/// hosts that drive a movie with no visual of their own.
pub fn dump_display_tree(context: &mut UpdateContext<'_>, max_depth: usize) -> String {
    use crate::display_object::{BoundsMode, TDisplayObjectContainer as _};
    fn walk(
        object: crate::display_object::DisplayObject<'_>,
        depth: usize,
        max_depth: usize,
        out: &mut String,
    ) {
        let bounds = object.world_bounds(BoundsMode::Engine);
        let name = object.name().map(|n| n.to_string()).unwrap_or_default();
        out.push_str(&format!(
            "{:indent$}{} x={} y={} bounds=({},{})-({},{}) visible={}\n",
            "",
            name,
            object.x().to_pixels(),
            object.y().to_pixels(),
            bounds.x_min.to_pixels(),
            bounds.y_min.to_pixels(),
            bounds.x_max.to_pixels(),
            bounds.y_max.to_pixels(),
            object.visible(),
            indent = depth * 2
        ));
        if depth < max_depth
            && let Some(container) = object.as_container()
        {
            for child in container.iter_render_list() {
                walk(child, depth + 1, max_depth, out);
            }
        }
    }
    let mut out = String::new();
    if let Some(root) = context.stage.root_clip() {
        walk(root, 0, max_depth, &mut out);
    }
    out
}

/// Read `name` on the object at `path`. A movie clip reference comes back as
/// its target path, which is how AVM1 finds the clip again.
pub fn get_avm1_path(context: &mut UpdateContext<'_>, path: &str, name: &str) -> Option<String> {
    let base_clip = context.stage.root_clip()?;
    let mut activation = Avm1Activation::from_nothing(
        context,
        Avm1ActivationIdentifier::root("[HostGetVariable]"),
        base_clip,
    );
    let object = avm1_object_at_path(&mut activation, path)?;
    let key = AvmString::new_utf8(activation.gc(), name);
    let value = object.get(key, &mut activation).ok()?;
    Some(match value {
        Avm1Value::MovieClip(_) => format!(
            "movieclip ref -> {}",
            value
                .as_object(&mut activation)
                .map(|o| format!(
                    "resolves ({:?})",
                    o.as_display_object().map(|d| d.path().to_string())
                ))
                .unwrap_or_else(|| "DANGLING".into())
        ),
        other => format!("{other:?}"),
    })
}

/// A picture the host hands a movie: `width` by `height` pixels of RGBA8,
/// row by row from the top, with alpha not premultiplied. (OpenHero patch.)
pub struct HostImage {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// The image source a host can install, as Scaleform's image loader: it is
/// given every `BitmapData.loadBitmap` name that starts with `img://`, such
/// as `img://gfx/icons/forceleap.dds:62,62`, and returns the picture, or
/// `None` to leave the call to the movie's own library. SWTOR loads ability
/// icons and portraits this way. (OpenHero patch.)
pub static IMAGE_PROVIDER: std::sync::OnceLock<
    Box<dyn Fn(&str) -> Option<HostImage> + Send + Sync>,
> = std::sync::OnceLock::new();

/// Ask the installed image source for `name`, when one is installed and
/// the name is an `img://` address.
pub fn host_image(name: &str) -> Option<HostImage> {
    if !name.starts_with("img://") {
        return None;
    }
    let provider = IMAGE_PROVIDER.get()?;
    provider(name).filter(|image| {
        image.width > 0
            && image.height > 0
            && image.rgba.len() == (image.width * image.height * 4) as usize
    })
}

/// The text translator a host can install, as Scaleform's Translator: it is
/// given every text a text field is set to and returns a replacement, or
/// `None` to keep the text. SWTOR writes `loc:<id>:<table>` keys this way.
pub static TEXT_TRANSLATOR: std::sync::OnceLock<Box<dyn Fn(&str) -> Option<String> + Send + Sync>> =
    std::sync::OnceLock::new();

/// Run the installed translator over `text`, when one is installed.
pub fn translate_text(text: &crate::string::WStr) -> Option<crate::string::WString> {
    let translator = TEXT_TRANSLATOR.get()?;
    let utf8 = text.to_utf8_lossy();
    translator(&utf8).map(|t| crate::string::WString::from_utf8(&t))
}
