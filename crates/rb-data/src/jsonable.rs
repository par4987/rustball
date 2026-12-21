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

/// Lee un número JSON como el tipo pedido, rechazando lo que no entra.
///
/// Un guardado corrupto puede traer `1e308`, `NaN` o un negativo en un campo
/// que no los admite. El cast `as` satura en silencio, así que antes el juego
/// arrancaba con valores absurdos; ahora se devuelve error y el llamador
/// decide (los campos opcionales caen a su valor por defecto).
trait JsonNumber: Sized {
    fn from_json_number(n: f64) -> Result<Self, String>;
}

macro_rules! impl_json_number {
    ($($ty:ty),* $(,)?) => {
        $(
            impl JsonNumber for $ty {
                fn from_json_number(n: f64) -> Result<Self, String> {
                    if !n.is_finite() || n < <$ty>::MIN as f64 || n > <$ty>::MAX as f64 {
                        return Err(format!(
                            "número fuera de rango para {}: {n}",
                            stringify!($ty)
                        ));
                    }
                    Ok(n as $ty)
                }
            }

            impl Jsonable for $ty {
                fn to_json(&self) -> Json {
                    Json::Num(*self as f64)
                }
                fn from_json(j: &Json) -> Result<Self, String> {
                    let n = j.as_f64().ok_or_else(|| "se esperaba número".to_string())?;
                    JsonNumber::from_json_number(n)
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
                $crate::jsonable::Json::Obj(vec![
                    $(
                        (
                            stringify!($field).to_string(),
                            $crate::jsonable::Jsonable::to_json(&self.$field),
                        )
                    ),*
                ])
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
                if !n.is_finite() || n < 0.0 || n > u32::MAX as f64 {
                    return Err(format!("id fuera de rango: {n}"));
                }
                Ok($ty(n as u32))
            }
        }
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_roundtrip_within_range() {
        assert_eq!(u8::from_json(&u8::MAX.to_json()).unwrap(), u8::MAX);
        assert_eq!(i8::from_json(&i8::MIN.to_json()).unwrap(), i8::MIN);
        assert_eq!(u32::from_json(&123u32.to_json()).unwrap(), 123);
        assert_eq!(u64::from_json(&u64::MAX.to_json()).unwrap(), u64::MAX);
        assert_eq!(f32::from_json(&1.5f32.to_json()).unwrap(), 1.5);
        assert_eq!(f64::from_json(&(-2.25f64).to_json()).unwrap(), -2.25);
        assert_eq!(usize::from_json(&7usize.to_json()).unwrap(), 7);
    }

    #[test]
    fn out_of_range_numbers_are_errors_not_saturation() {
        for bad in [
            Json::Num(1e308),
            Json::Num(-1.0),
            Json::Num(f64::NAN),
            Json::Num(f64::INFINITY),
        ] {
            assert!(u8::from_json(&bad).is_err(), "u8 aceptó {bad:?}");
            assert!(u32::from_json(&bad).is_err(), "u32 aceptó {bad:?}");
        }
        // Un entero con signo sí acepta negativos, pero no pasarse del rango.
        assert_eq!(i8::from_json(&Json::Num(-5.0)).unwrap(), -5);
        assert!(i8::from_json(&Json::Num(200.0)).is_err());
        // f32 no puede con un valor de f64 desmedido.
        assert!(f32::from_json(&Json::Num(1e308)).is_err());
        // Los bordes exactos entran.
        assert_eq!(u8::from_json(&Json::Num(255.0)).unwrap(), 255);
        assert!(u8::from_json(&Json::Num(256.0))
            .unwrap_err()
            .contains("fuera de rango"));
    }

    #[test]
    fn fractional_numbers_still_truncate_for_integers() {
        // Comportamiento histórico: el JSON del juego escribe enteros como 5.0.
        assert_eq!(u8::from_json(&Json::Num(5.0)).unwrap(), 5);
        assert_eq!(u8::from_json(&Json::Num(5.9)).unwrap(), 5);
    }

    #[test]
    fn ids_reject_out_of_range_numbers() {
        use crate::TeamId;
        assert_eq!(TeamId::from_json(&TeamId(7).to_json()).unwrap(), TeamId(7));
        for bad in [
            Json::Num(-1.0),
            Json::Num(u32::MAX as f64 + 1.0),
            Json::Num(f64::NAN),
        ] {
            assert!(TeamId::from_json(&bad).is_err(), "TeamId aceptó {bad:?}");
        }
    }
}
