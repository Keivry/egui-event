use {
    crate::{EventPayload, private},
    std::{any::Any, sync::Arc},
};

// Mark Payload as a valid EventPayload implementor (sealed).
impl private::Sealed for Payload {}

/// Dynamically typed event payload.
///
/// `Composite` allows nesting multiple `Payload` values (e.g. tuples).
/// `Custom` wraps any `Send + Sync + 'static` value behind an `Arc` so that
/// the type erases cleanly and the value can be cheaply cloned / shared across
/// threads.
///
/// # Variant naming note
/// The string variant is named `Str` (not `String`) to avoid shadowing the
/// standard-library `String` type inside `match` arms and `From` impls.
#[non_exhaustive]
#[derive(Clone, Debug)]
pub enum Payload {
    None,
    Bool(bool),

    I8(i8),
    I16(i16),
    I32(i32),
    I64(i64),
    I128(i128),

    U8(u8),
    U16(u16),
    U32(u32),
    U64(u64),
    U128(u128),
    Usize(usize),
    Isize(isize),

    F32(f32),
    F64(f64),

    /// A UTF-8 string payload.
    Str(String),

    /// Composite value (tuple, list, …).
    Composite(Vec<Payload>),

    /// Arbitrary user-defined type, accessible via [`EventPayload::as_any`].
    Custom(Arc<dyn Any + Send + Sync>),
}

impl Payload {
    /// Wrap any `Send + Sync + 'static` value as a [`Payload::Custom`].
    pub fn custom<T: Any + Send + Sync + 'static>(val: T) -> Self { Payload::Custom(Arc::new(val)) }

    /// Destructure a 2-element [`Payload::Composite`] payload.
    ///
    /// Returns `Some((&A, &B))` when the payload is `Composite` with exactly two
    /// elements whose types match `A` and `B`; `None` otherwise.
    ///
    /// # Example
    /// ```rust
    /// use egui_event::Payload;
    ///
    /// let pair: Payload = (1_i32, 2_i64).into();
    /// let (x, y) = pair.as_pair::<i32, i64>().unwrap();
    /// assert_eq!(*x, 1);
    /// assert_eq!(*y, 2);
    /// ```
    #[must_use]
    pub fn as_pair<A: 'static, B: 'static>(&self) -> Option<(&A, &B)> {
        if let Payload::Composite(vs) = self
            && vs.len() == 2
        {
            let a = vs[0].as_any().downcast_ref::<A>()?;
            let b = vs[1].as_any().downcast_ref::<B>()?;
            return Some((a, b));
        }
        None
    }

    /// Destructure a 3-element [`Payload::Composite`] payload.
    ///
    /// Returns `Some((&A, &B, &C))` when the payload is `Composite` with exactly
    /// three elements whose types match `A`, `B`, and `C`; `None` otherwise.
    ///
    /// # Example
    /// ```rust
    /// use egui_event::Payload;
    ///
    /// let triple: Payload = (1_i32, 2_i64, "hi").into();
    /// let (x, y, z) = triple.as_triple::<i32, i64, String>().unwrap();
    /// assert_eq!(*x, 1);
    /// assert_eq!(*y, 2);
    /// assert_eq!(z, "hi");
    /// ```
    #[must_use]
    pub fn as_triple<A: 'static, B: 'static, C: 'static>(&self) -> Option<(&A, &B, &C)> {
        if let Payload::Composite(vs) = self
            && vs.len() == 3
        {
            let a = vs[0].as_any().downcast_ref::<A>()?;
            let b = vs[1].as_any().downcast_ref::<B>()?;
            let c = vs[2].as_any().downcast_ref::<C>()?;
            return Some((a, b, c));
        }
        None
    }

    /// Destructure a 4-element [`Payload::Composite`] payload.
    ///
    /// Returns `Some((&A, &B, &C, &D))` when the payload is `Composite` with exactly
    /// four elements whose types match; `None` otherwise.
    #[must_use]
    pub fn as_quad<A: 'static, B: 'static, C: 'static, D: 'static>(
        &self,
    ) -> Option<(&A, &B, &C, &D)> {
        if let Payload::Composite(vs) = self
            && vs.len() == 4
        {
            let a = vs[0].as_any().downcast_ref::<A>()?;
            let b = vs[1].as_any().downcast_ref::<B>()?;
            let c = vs[2].as_any().downcast_ref::<C>()?;
            let d = vs[3].as_any().downcast_ref::<D>()?;
            return Some((a, b, c, d));
        }
        None
    }
    /// Build a 2-element [`Payload::Composite`] from two values.
    ///
    /// Equivalent to `Payload::from((a, b))` but more explicit at call sites.
    ///
    /// # Example
    /// ```rust
    /// use egui_event::Payload;
    ///
    /// let p = Payload::pair(1_i32, "hello");
    /// let (a, b) = p.as_pair::<i32, String>().unwrap();
    /// assert_eq!(*a, 1);
    /// assert_eq!(b, "hello");
    /// ```
    pub fn pair<A: Into<Payload>, B: Into<Payload>>(a: A, b: B) -> Self {
        Payload::Composite(vec![a.into(), b.into()])
    }

    /// Build a 3-element [`Payload::Composite`] from three values.
    ///
    /// Equivalent to `Payload::from((a, b, c))` but more explicit at call sites.
    ///
    /// # Example
    /// ```rust
    /// use egui_event::Payload;
    ///
    /// let p = Payload::triple(1_i32, 2_i64, true);
    /// let (a, b, c) = p.as_triple::<i32, i64, bool>().unwrap();
    /// assert_eq!((*a, *b, *c), (1, 2, true));
    /// ```
    pub fn triple<A: Into<Payload>, B: Into<Payload>, C: Into<Payload>>(
        a: A,
        b: B,
        c: C,
    ) -> Self {
        Payload::Composite(vec![a.into(), b.into(), c.into()])
    }
}

impl EventPayload for Payload {
    /// Returns a reference to the inner value for downcasting.
    ///
    /// * `Custom`  — returns a reference to the wrapped value (the user's type, not the `Arc`
    ///   itself).
    /// * Primitive variants — returns a reference to the primitive.
    /// * `Composite` — returns a reference to the `Vec<Payload>`.
    /// * `None`    — returns `&()` so `try_extract!(data, ())` tests for no-data payload.
    /// * `Str(s)`  — returns `&String`.  Use `try_extract!(data, str)` to get `&str` directly
    ///   (preferred), or `try_extract!(data, String)` if you need a `&String`.
    fn as_any(&self) -> &dyn Any {
        match self {
            Payload::Custom(v) => v.as_ref(),
            Payload::Bool(v) => v,
            Payload::I8(v) => v,
            Payload::I16(v) => v,
            Payload::I32(v) => v,
            Payload::I64(v) => v,
            Payload::I128(v) => v,
            Payload::U8(v) => v,
            Payload::U16(v) => v,
            Payload::U32(v) => v,
            Payload::U64(v) => v,
            Payload::U128(v) => v,
            Payload::Usize(v) => v,
            Payload::Isize(v) => v,
            Payload::F32(v) => v,
            Payload::F64(v) => v,
            Payload::Str(v) => v,
            Payload::Composite(v) => v,
            Payload::None => &(),
        }
    }

    fn is_none(&self) -> bool { matches!(self, Payload::None) }

    fn as_slice(&self) -> Option<&[Payload]> {
        if let Payload::Composite(vs) = self {
            Some(vs.as_slice())
        } else {
            None
        }
    }
}

// ── PartialEq ───────────────────────────────────────────────────────────────

/// Structural equality for all variants.
///
/// # Floating-point caveat
///
/// `F32` and `F64` comparisons use the built-in `==` operator, which means
/// `NaN != NaN` per IEEE 754.  If you need total-order comparison for
/// floating-point payloads, downcast via [`EventPayload::as_any`] and compare
/// with [`f32::total_cmp`] / [`f64::total_cmp`] yourself.
///
/// # `Custom` variant
///
/// `Custom` uses pointer identity ([`Arc::ptr_eq`]): two `Custom` values are
/// equal iff they wrap the same `Arc` allocation.  To compare custom payloads
/// by value, downcast them with [`EventPayload::as_any`] and compare the
/// concrete type.
impl PartialEq for Payload {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Payload::None, Payload::None) => true,
            (Payload::Bool(a), Payload::Bool(b)) => a == b,
            (Payload::I8(a), Payload::I8(b)) => a == b,
            (Payload::I16(a), Payload::I16(b)) => a == b,
            (Payload::I32(a), Payload::I32(b)) => a == b,
            (Payload::I64(a), Payload::I64(b)) => a == b,
            (Payload::I128(a), Payload::I128(b)) => a == b,
            (Payload::U8(a), Payload::U8(b)) => a == b,
            (Payload::U16(a), Payload::U16(b)) => a == b,
            (Payload::U32(a), Payload::U32(b)) => a == b,
            (Payload::U64(a), Payload::U64(b)) => a == b,
            (Payload::U128(a), Payload::U128(b)) => a == b,
            (Payload::Usize(a), Payload::Usize(b)) => a == b,
            (Payload::Isize(a), Payload::Isize(b)) => a == b,
            (Payload::F32(a), Payload::F32(b)) => a == b,
            (Payload::F64(a), Payload::F64(b)) => a == b,
            (Payload::Str(a), Payload::Str(b)) => a == b,
            (Payload::Composite(a), Payload::Composite(b)) => a == b,
            // Custom: compare by pointer identity (Arc::ptr_eq).
            // Two Custom values wrapping the same Arc are considered equal;
            // two distinct Arcs are not, even if their contents happen to be
            // equivalent.  There is no safe way to compare the inner values
            // without knowing the concrete type.
            (Payload::Custom(a), Payload::Custom(b)) => Arc::ptr_eq(a, b),
            _ => false,
        }
    }
}

// ── From impls ──────────────────────────────────────────────────────────────

impl From<bool> for Payload {
    fn from(v: bool) -> Self { Payload::Bool(v) }
}
impl From<i8> for Payload {
    fn from(v: i8) -> Self { Payload::I8(v) }
}
impl From<i16> for Payload {
    fn from(v: i16) -> Self { Payload::I16(v) }
}
impl From<u8> for Payload {
    fn from(v: u8) -> Self { Payload::U8(v) }
}
impl From<u16> for Payload {
    fn from(v: u16) -> Self { Payload::U16(v) }
}
impl From<i32> for Payload {
    fn from(v: i32) -> Self { Payload::I32(v) }
}
impl From<i64> for Payload {
    fn from(v: i64) -> Self { Payload::I64(v) }
}
impl From<i128> for Payload {
    fn from(v: i128) -> Self { Payload::I128(v) }
}
impl From<u32> for Payload {
    fn from(v: u32) -> Self { Payload::U32(v) }
}
impl From<u64> for Payload {
    fn from(v: u64) -> Self { Payload::U64(v) }
}
impl From<u128> for Payload {
    fn from(v: u128) -> Self { Payload::U128(v) }
}
impl From<usize> for Payload {
    fn from(v: usize) -> Self { Payload::Usize(v) }
}
impl From<isize> for Payload {
    fn from(v: isize) -> Self { Payload::Isize(v) }
}
impl From<f32> for Payload {
    fn from(v: f32) -> Self { Payload::F32(v) }
}
impl From<f64> for Payload {
    fn from(v: f64) -> Self { Payload::F64(v) }
}
impl From<String> for Payload {
    fn from(v: String) -> Self { Payload::Str(v) }
}
impl From<&str> for Payload {
    fn from(v: &str) -> Self { Payload::Str(v.to_string()) }
}
impl From<Vec<Payload>> for Payload {
    fn from(v: Vec<Payload>) -> Self { Payload::Composite(v) }
}

// Tuple From impls are provided up to 4-tuples.
// For larger tuples use: Payload::from(vec![a.into(), b.into(), ...])

impl<T1, T2> From<(T1, T2)> for Payload
where
    T1: Into<Payload>,
    T2: Into<Payload>,
{
    fn from((a, b): (T1, T2)) -> Self { Payload::Composite(vec![a.into(), b.into()]) }
}

impl<T1, T2, T3> From<(T1, T2, T3)> for Payload
where
    T1: Into<Payload>,
    T2: Into<Payload>,
    T3: Into<Payload>,
{
    fn from((a, b, c): (T1, T2, T3)) -> Self {
        Payload::Composite(vec![a.into(), b.into(), c.into()])
    }
}

impl<T1, T2, T3, T4> From<(T1, T2, T3, T4)> for Payload
where
    T1: Into<Payload>,
    T2: Into<Payload>,
    T3: Into<Payload>,
    T4: Into<Payload>,
{
    fn from((a, b, c, d): (T1, T2, T3, T4)) -> Self {
        Payload::Composite(vec![a.into(), b.into(), c.into(), d.into()])
    }
}
