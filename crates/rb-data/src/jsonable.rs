//! Serialización JSON sin dependencias: trait `Jsonable` + macros.

pub use rb_core::json::Json;

pub trait Jsonable: Sized {
    fn to_json(&self) -> Json;
    fn from_json(j: &Json) -> Result<Self, String>;
}

pub fn field<'a>(j: &'a Json, key: &str) -> Result<&'a Json, String> {
    j.get(key)
        .ok_or_else(|| format!("campo faltante: '{key}' en objeto JSON"))
}

/// Lee un campo opcional: si falta en el JSON devuelve `fallback`.
///
/// Es la base de la compatibilidad hacia atrás de los guardados: los campos
/// nuevos se agregan al modelo sin romper los archivos viejos.
pub fn field_or<T: Jsonable>(j: &Json, key: &str, fallback: T) -> Result<T, String> {
    match j.get(key) {
        Some(value) => T::from_json(value),
        None => Ok(fallback),
    }
}

pub fn as_object(j: &Json) -> Result<&[(String, Json)], String> {
    j.as_obj().ok_or_else(|| "se esperaba un objeto JSON".to_string())
}

pub fn as_array(j: &Json) -> Result<&[Json], String> {
    j.as_arr().ok_or_else(|| "se esperaba un array JSON".to_string())
}

impl Jsonable for bool {
    fn to_json(&self) -> Json {
        Json::Bool(*self)
    }
    fn from_json(j: &Json) -> Result<Self, String> {
        j.as_bool().ok_or_else(|| "se esperaba bool".to_string())
    }
}

macro_rules! impl_json_number {
    ($($ty:ty),* $(,)?) => {
        $(
            impl Jsonable for $ty {
                fn to_json(&self) -> Json {
                    Json::Num(*self as f64)
                }
                fn from_json(j: &Json) -> Result<Self, String> {
                    let n = j.as_f64().ok_or_else(|| "se esperaba número".to_string())?;
                    Ok(n as $ty)
                }
            }
        )*
    };
}

impl_json_number!(u8, u16, u32, u64, i8, i16, i32, i64, usize, f32, f64);

impl Jsonable for String {
    fn to_json(&self) -> Json {
        Json::Str(self.clone())
    }
    fn from_json(j: &Json) -> Result<Self, String> {
        j.as_str()
            .map(|s| s.to_string())
            .ok_or_else(|| "se esperaba string".to_string())
    }
}

impl<T: Jsonable> Jsonable for Vec<T> {
    fn to_json(&self) -> Json {
        Json::Arr(self.iter().map(Jsonable::to_json).collect())
    }
    fn from_json(j: &Json) -> Result<Self, String> {
        as_array(j)?.iter().map(Jsonable::from_json).collect()
    }
}

impl<T: Jsonable> Jsonable for Option<T> {
    fn to_json(&self) -> Json {
        match self {
            Some(v) => v.to_json(),
            None => Json::Null,
        }
    }
    fn from_json(j: &Json) -> Result<Self, String> {
        if j.is_null() {
            Ok(None)
        } else {
            Ok(Some(T::from_json(j)?))
        }
    }
}

/// Implementa `Jsonable` para una struct con campos que ya implementan `Jsonable`.
#[macro_export]
macro_rules! impl_json_struct {
    ($ty:ident { $($field:ident),* $(,)? }) => {
        impl $crate::jsonable::Jsonable for $ty {
            fn to_json(&self) -> $crate::jsonable::Json {
                let mut fields: Vec<(String, $crate::jsonable::Json)> = Vec::new();
                $(
                    fields.push((
                        stringify!($field).to_string(),
                        $crate::jsonable::Jsonable::to_json(&self.$field),
                    ));
                )*
                $crate::jsonable::Json::Obj(fields)
            }

            fn from_json(j: &$crate::jsonable::Json) -> Result<Self, String> {
                Ok(Self {
                    $(
                        $field: $crate::jsonable::Jsonable::from_json(
                            $crate::jsonable::field(j, stringify!($field))?,
                        )?,
                    )*
                })
            }
        }
    };
}

/// Implementa `Jsonable` para un enum de variantes unitarias.
#[macro_export]
macro_rules! impl_json_enum {
    ($ty:ident { $($variant:ident),+ $(,)? }) => {
        impl $crate::jsonable::Jsonable for $ty {
            fn to_json(&self) -> $crate::jsonable::Json {
                let name = match self {
                    $( $ty::$variant => stringify!($variant), )+
                };
                $crate::jsonable::Json::Str(name.to_string())
            }

            fn from_json(j: &$crate::jsonable::Json) -> Result<Self, String> {
                let s = j
                    .as_str()
                    .ok_or_else(|| format!("se esperaba string para {}", stringify!($ty)))?;
                match s {
                    $( stringify!($variant) => Ok($ty::$variant), )+
                    other => Err(format!(
                        "variante desconocida '{other}' para {}",
                        stringify!($ty)
                    )),
                }
            }
        }
    };
}

/// Implementa `Jsonable` para un id newtype `pub struct XId(pub u32)`.
#[macro_export]
macro_rules! impl_json_id {
    ($ty:ident) => {
        impl $crate::jsonable::Jsonable for $ty {
            fn to_json(&self) -> $crate::jsonable::Json {
                $crate::jsonable::Json::Num(self.0 as f64)
            }
            fn from_json(j: &$crate::jsonable::Json) -> Result<Self, String> {
                let n = j
                    .as_f64()
                    .ok_or_else(|| "se esperaba id numérico".to_string())?;
                Ok($ty(n as u32))
            }
        }
    };
}
