//! The object heap: every reference-type value (array, matrix, map, UDT
//! instance) is an [`Obj`] in a [`Heap`], addressed by `Value::Ref(id)`.
//!
//! The runtime owns the committed heap. A confirmed bar mutates it in place;
//! an unconfirmed (realtime) update runs on a clone that is dropped afterwards,
//! so `var` collections roll back like every other `var` value. Unreachable
//! objects are reclaimed by a mark-and-sweep pass after confirmed bars.

use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

use crate::types::Value;

type Res<T> = Result<T, String>;

/// Largest number of elements in an array or matrix (Pine's limit).
pub(crate) const MAX_ELEMENTS: usize = 100_000;
/// Largest number of key-value pairs in a map.
pub(crate) const MAX_MAP_PAIRS: usize = 50_000;

/// A heap object.
#[derive(Clone, Debug)]
pub(crate) enum Obj {
    Array(VecDeque<Value>),
    /// `array.slice()`: a view of `len` elements of the array `base` from
    /// `from`. Reads and writes go to the base array.
    Slice {
        base: u32,
        from: usize,
        len: usize,
    },
    Matrix(Matrix),
    Map(PMap),
    Udt(Udt),
}

/// A row-major matrix.
#[derive(Clone, Debug, Default)]
pub(crate) struct Matrix {
    pub rows: usize,
    pub cols: usize,
    pub data: Vec<Value>,
}

impl Matrix {
    pub fn new(rows: usize, cols: usize, init: Value) -> Matrix {
        Matrix {
            rows,
            cols,
            data: vec![init; rows * cols],
        }
    }

    pub fn at(&self, r: usize, c: usize) -> &Value {
        &self.data[r * self.cols + c]
    }
}

/// An instance of a user-defined type: its type id (index in the program's
/// type table) and its field values in declaration order.
#[derive(Clone, Debug)]
pub(crate) struct Udt {
    pub ty: u32,
    pub fields: Vec<Value>,
}

/// A hashable map key (value types only).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Key {
    Na,
    Int(i64),
    Float(u64),
    Bool(bool),
    Str(Arc<str>),
    Color(u32),
    Enum(u32),
}

impl Key {
    pub fn of(v: &Value) -> Key {
        match v {
            Value::Int(i) => Key::Int(*i),
            Value::Float(f) if f.is_nan() => Key::Na,
            // `0.0 == -0.0`: one key.
            Value::Float(f) => Key::Float(if *f == 0.0 { 0 } else { f.to_bits() }),
            Value::Bool(b) => Key::Bool(*b),
            Value::Str(s) => Key::Str(s.clone()),
            Value::Color(c) => Key::Color(*c),
            Value::Enum(o, _) => Key::Enum(*o),
            _ => Key::Na,
        }
    }
}

/// An insertion-ordered map. Removed entries leave a hole until the next
/// compaction, so removal is O(1) amortised and order is kept.
#[derive(Clone, Debug, Default)]
pub(crate) struct PMap {
    entries: Vec<Option<(Value, Value)>>,
    index: HashMap<Key, usize>,
}

impl PMap {
    pub fn len(&self) -> usize {
        self.index.len()
    }

    pub fn get(&self, k: &Value) -> Option<&Value> {
        let i = *self.index.get(&Key::of(k))?;
        self.entries[i].as_ref().map(|(_, v)| v)
    }

    pub fn contains(&self, k: &Value) -> bool {
        self.index.contains_key(&Key::of(k))
    }

    /// Inserts or replaces (keeping the position); returns the previous value.
    pub fn put(&mut self, k: Value, v: Value) -> Res<Option<Value>> {
        let key = Key::of(&k);
        if let Some(&i) = self.index.get(&key) {
            let old = self.entries[i].replace((k, v));
            return Ok(old.map(|(_, v)| v));
        }
        if self.len() >= MAX_MAP_PAIRS {
            return Err(format!(
                "Map is too large. Maximum number of key-value pairs is {MAX_MAP_PAIRS}"
            ));
        }
        self.index.insert(key, self.entries.len());
        self.entries.push(Some((k, v)));
        Ok(None)
    }

    pub fn remove(&mut self, k: &Value) -> Option<Value> {
        let i = self.index.remove(&Key::of(k))?;
        let old = self.entries[i].take().map(|(_, v)| v);
        if self.entries.len() > 32 && self.index.len() * 2 < self.entries.len() {
            self.compact();
        }
        old
    }

    fn compact(&mut self) {
        self.entries.retain(Option::is_some);
        self.index.clear();
        for (i, (k, _)) in self.entries.iter().flatten().enumerate() {
            self.index.insert(Key::of(k), i);
        }
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.index.clear();
    }

    /// Pairs in insertion order.
    pub fn iter(&self) -> impl Iterator<Item = (&Value, &Value)> {
        self.entries.iter().flatten().map(|(k, v)| (k, v))
    }
}

/// A read-only view of an array or slice.
#[derive(Clone, Copy)]
pub(crate) struct ArrView<'a> {
    data: &'a VecDeque<Value>,
    from: usize,
    len: usize,
}

impl<'a> ArrView<'a> {
    pub fn len(&self) -> usize {
        self.len
    }

    pub fn get(&self, i: usize) -> &'a Value {
        &self.data[self.from + i]
    }

    pub fn iter(&self) -> std::collections::vec_deque::Iter<'a, Value> {
        self.data.range(self.from..self.from + self.len)
    }

    pub fn to_vec(self) -> Vec<Value> {
        self.iter().cloned().collect()
    }
}

/// The object store. Ids are indices; freed ids are reused.
#[derive(Clone, Debug, Default)]
pub(crate) struct Heap {
    objs: Vec<Option<Obj>>,
    free: Vec<u32>,
    /// Allocations since the last collection.
    allocs: usize,
}

fn na_id<T>(what: &str) -> Res<T> {
    Err(format!(
        "Cannot call {what} methods when the ID of {what} is 'na'"
    ))
}

impl Heap {
    pub fn alloc(&mut self, obj: Obj) -> Value {
        self.allocs += 1;
        let id = match self.free.pop() {
            Some(id) => {
                self.objs[id as usize] = Some(obj);
                id
            }
            None => {
                self.objs.push(Some(obj));
                (self.objs.len() - 1) as u32
            }
        };
        Value::Ref(id)
    }

    pub fn get(&self, v: &Value) -> Option<&Obj> {
        match v {
            Value::Ref(id) => self.objs.get(*id as usize)?.as_ref(),
            _ => None,
        }
    }

    pub fn get_mut(&mut self, v: &Value) -> Option<&mut Obj> {
        match v {
            Value::Ref(id) => self.objs.get_mut(*id as usize)?.as_mut(),
            _ => None,
        }
    }

    /// Number of live objects.
    pub fn live(&self) -> usize {
        self.objs.len() - self.free.len()
    }

    // ---------- arrays ----------

    /// Reads an array (or a slice of one).
    pub fn array(&self, v: &Value) -> Res<ArrView<'_>> {
        match self.get(v) {
            Some(Obj::Array(d)) => Ok(ArrView {
                data: d,
                from: 0,
                len: d.len(),
            }),
            Some(Obj::Slice { base, from, len }) => match self.objs.get(*base as usize) {
                Some(Some(Obj::Array(d))) => {
                    let from = (*from).min(d.len());
                    Ok(ArrView {
                        data: d,
                        from,
                        len: (*len).min(d.len() - from),
                    })
                }
                _ => Err("The parent array of a slice no longer exists".to_owned()),
            },
            _ => na_id("array"),
        }
    }

    /// Mutates an array. For a slice the elements are taken out of the base
    /// array, changed and put back; a slice that grows or shrinks makes its
    /// base grow or shrink at the same place.
    pub fn array_mut<R>(
        &mut self,
        v: &Value,
        f: impl FnOnce(&mut VecDeque<Value>) -> Res<R>,
    ) -> Res<R> {
        let (base, from, len) = match self.get_mut(v) {
            Some(Obj::Array(d)) => {
                let r = f(d)?;
                return check_size(d.len()).map(|()| r);
            }
            Some(Obj::Slice { base, from, len }) => (*base, *from, *len),
            _ => return na_id("array"),
        };
        let Some(Some(Obj::Array(d))) = self.objs.get_mut(base as usize) else {
            return Err("The parent array of a slice no longer exists".to_owned());
        };
        let from = from.min(d.len());
        let len = len.min(d.len() - from);
        let mut part: VecDeque<Value> = d.range(from..from + len).cloned().collect();
        let r = f(&mut part)?;
        let new_len = part.len();
        if new_len == len {
            for (i, x) in part.into_iter().enumerate() {
                d[from + i] = x;
            }
        } else {
            let tail: Vec<Value> = d.drain(from + len..).collect();
            d.truncate(from);
            d.extend(part);
            d.extend(tail);
            check_size(d.len())?;
            if let Some(Obj::Slice { len, .. }) = self.get_mut(v) {
                *len = new_len;
            }
        }
        Ok(r)
    }

    /// Creates a slice of `v` (which may itself be a slice).
    pub fn slice(&mut self, v: &Value, from: usize, to: usize) -> Res<Value> {
        let (base, offset) = match self.get(v) {
            Some(Obj::Array(_)) => match v {
                Value::Ref(id) => (*id, 0),
                _ => return na_id("array"),
            },
            Some(Obj::Slice { base, from, .. }) => (*base, *from),
            _ => return na_id("array"),
        };
        Ok(self.alloc(Obj::Slice {
            base,
            from: offset + from,
            len: to - from,
        }))
    }

    pub fn new_array(&mut self, items: VecDeque<Value>) -> Res<Value> {
        check_size(items.len())?;
        Ok(self.alloc(Obj::Array(items)))
    }

    // ---------- matrices, maps, objects ----------

    pub fn matrix(&self, v: &Value) -> Res<&Matrix> {
        match self.get(v) {
            Some(Obj::Matrix(m)) => Ok(m),
            _ => na_id("matrix"),
        }
    }

    pub fn matrix_mut(&mut self, v: &Value) -> Res<&mut Matrix> {
        match self.get_mut(v) {
            Some(Obj::Matrix(m)) => Ok(m),
            _ => na_id("matrix"),
        }
    }

    pub fn new_matrix(&mut self, m: Matrix) -> Res<Value> {
        check_matrix(m.rows * m.cols)?;
        Ok(self.alloc(Obj::Matrix(m)))
    }

    pub fn map(&self, v: &Value) -> Res<&PMap> {
        match self.get(v) {
            Some(Obj::Map(m)) => Ok(m),
            _ => na_id("map"),
        }
    }

    pub fn map_mut(&mut self, v: &Value) -> Res<&mut PMap> {
        match self.get_mut(v) {
            Some(Obj::Map(m)) => Ok(m),
            _ => na_id("map"),
        }
    }

    /// Field values of a UDT instance (`None` for `na` or another kind).
    pub fn udt_fields(&self, v: &Value) -> Option<&[Value]> {
        match self.get(v) {
            Some(Obj::Udt(u)) => Some(&u.fields),
            _ => None,
        }
    }

    pub fn udt_mut(&mut self, v: &Value) -> Option<&mut Udt> {
        match self.get_mut(v) {
            Some(Obj::Udt(u)) => Some(u),
            _ => None,
        }
    }

    // ---------- garbage collection ----------

    /// Whether enough was allocated since the last collection to make one
    /// worthwhile (amortised O(1) per allocation).
    pub fn wants_collect(&self) -> bool {
        self.allocs > 4096.max(self.live())
    }

    /// Ids reachable from `roots`.
    pub fn reachable<'v>(&self, roots: impl IntoIterator<Item = &'v Value>) -> Vec<bool> {
        let mut marks = vec![false; self.objs.len()];
        let mut stack: Vec<u32> = Vec::new();
        let push = |v: &Value, stack: &mut Vec<u32>| {
            if let Value::Ref(id) = v {
                stack.push(*id);
            }
        };
        for r in roots {
            push(r, &mut stack);
        }
        while let Some(id) = stack.pop() {
            let i = id as usize;
            if i >= marks.len() || marks[i] {
                continue;
            }
            marks[i] = true;
            let Some(Some(obj)) = self.objs.get(i) else {
                continue;
            };
            match obj {
                Obj::Array(d) => d.iter().for_each(|v| push(v, &mut stack)),
                Obj::Slice { base, .. } => stack.push(*base),
                Obj::Matrix(m) => m.data.iter().for_each(|v| push(v, &mut stack)),
                Obj::Map(m) => m.iter().for_each(|(k, v)| {
                    push(k, &mut stack);
                    push(v, &mut stack);
                }),
                Obj::Udt(u) => u.fields.iter().for_each(|v| push(v, &mut stack)),
            }
        }
        marks
    }

    /// Frees every object not reachable from `roots`.
    pub fn collect<'v>(&mut self, roots: impl IntoIterator<Item = &'v Value>) {
        let marks = self.reachable(roots);
        for (i, live) in marks.iter().enumerate() {
            if !live && self.objs[i].is_some() {
                self.objs[i] = None;
                self.free.push(i as u32);
            }
        }
        // Shrink a trailing run of free ids so the heap does not stay large.
        while matches!(self.objs.last(), Some(None)) {
            self.objs.pop();
        }
        let n = self.objs.len() as u32;
        self.free.retain(|&id| id < n);
        self.allocs = 0;
    }

    /// Copies the objects reachable from `roots` in `src` (a preview heap
    /// that started as a clone of this one) into this heap under the same
    /// ids. Used to keep `varip` state after an unconfirmed update.
    pub fn adopt_from<'v>(&mut self, src: &Heap, roots: impl IntoIterator<Item = &'v Value>) {
        let marks = src.reachable(roots);
        for (i, live) in marks.iter().enumerate() {
            if *live && let Some(Some(obj)) = src.objs.get(i) {
                self.put(i as u32, obj.clone());
            }
        }
    }

    /// Stores `obj` under `id`, growing the heap if needed.
    pub fn put(&mut self, id: u32, obj: Obj) {
        let i = id as usize;
        while self.objs.len() <= i {
            self.free.push(self.objs.len() as u32);
            self.objs.push(None);
        }
        if self.objs[i].is_none() {
            self.free.retain(|&f| f != id);
        }
        self.objs[i] = Some(obj);
    }

    /// Every live object with its id.
    pub fn objects(&self) -> impl Iterator<Item = (u32, &Obj)> {
        self.objs
            .iter()
            .enumerate()
            .filter_map(|(i, o)| o.as_ref().map(|o| (i as u32, o)))
    }
}

pub(crate) fn check_size(n: usize) -> Res<()> {
    if n > MAX_ELEMENTS {
        return Err(format!(
            "Array is too large. Maximum size is {MAX_ELEMENTS}"
        ));
    }
    Ok(())
}

pub(crate) fn check_matrix(n: usize) -> Res<()> {
    if n > MAX_ELEMENTS {
        return Err(format!(
            "Matrix is too large. Maximum size of the matrix is {MAX_ELEMENTS} elements"
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn arr(h: &mut Heap, xs: &[i64]) -> Value {
        h.new_array(xs.iter().map(|&x| Value::Int(x)).collect())
            .unwrap()
    }

    fn ints(h: &Heap, v: &Value) -> Vec<i64> {
        h.array(v)
            .unwrap()
            .iter()
            .map(|x| match x {
                Value::Int(i) => *i,
                _ => -999,
            })
            .collect()
    }

    #[test]
    fn slices_write_through_and_resize_the_base() {
        let mut h = Heap::default();
        let a = arr(&mut h, &[1, 2, 3, 4, 5]);
        let s = h.slice(&a, 1, 3).unwrap();
        assert_eq!(ints(&h, &s), [2, 3]);
        h.array_mut(&s, |d| {
            d[0] = Value::Int(20);
            Ok(())
        })
        .unwrap();
        assert_eq!(ints(&h, &a), [1, 20, 3, 4, 5]);
        h.array_mut(&s, |d| {
            d.push_back(Value::Int(9));
            Ok(())
        })
        .unwrap();
        assert_eq!(ints(&h, &a), [1, 20, 3, 9, 4, 5]);
        assert_eq!(ints(&h, &s), [20, 3, 9]);
        // The base shrinks: the slice shrinks with it.
        h.array_mut(&a, |d| {
            d.truncate(2);
            Ok(())
        })
        .unwrap();
        assert_eq!(ints(&h, &s), [20]);
    }

    #[test]
    fn map_keeps_insertion_order_and_compacts() {
        let mut m = PMap::default();
        for i in 0..100 {
            m.put(Value::Int(i), Value::Int(i * 10)).unwrap();
        }
        for i in 0..80 {
            assert_eq!(m.remove(&Value::Int(i)), Some(Value::Int(i * 10)));
        }
        assert_eq!(
            m.put(Value::Int(85), Value::Int(1)).unwrap(),
            Some(Value::Int(850))
        );
        m.put(Value::Int(3), Value::Int(3)).unwrap();
        let keys: Vec<_> = m.iter().map(|(k, _)| k.clone()).collect();
        assert_eq!(keys.len(), 21);
        assert_eq!(keys[5], Value::Int(85));
        assert_eq!(keys[20], Value::Int(3));
        assert_eq!(m.get(&Value::Int(85)), Some(&Value::Int(1)));
        assert_eq!(m.get(&Value::Float(85.0)), None);
    }

    #[test]
    fn gc_frees_unreachable_and_keeps_cycles_reachable_from_roots() {
        let mut h = Heap::default();
        let a = arr(&mut h, &[1]);
        let inner = arr(&mut h, &[2]);
        let outer = h.new_array([inner.clone()].into_iter().collect()).unwrap();
        let _garbage = arr(&mut h, &[3]);
        h.collect([&outer]);
        assert!(h.get(&a).is_none());
        assert_eq!(ints(&h, &inner), [2]);
        assert_eq!(h.live(), 2);
        let b = arr(&mut h, &[4]);
        assert!(matches!(b, Value::Ref(0)), "freed ids are reused");
    }

    #[test]
    fn adopt_copies_reachable_objects() {
        let mut h = Heap::default();
        let a = arr(&mut h, &[1]);
        let mut preview = h.clone();
        preview
            .array_mut(&a, |d| {
                d.push_back(Value::Int(2));
                Ok(())
            })
            .unwrap();
        let fresh = arr(&mut preview, &[7]);
        h.adopt_from(&preview, [&a, &fresh]);
        assert_eq!(ints(&h, &a), [1, 2]);
        assert_eq!(ints(&h, &fresh), [7]);
        let next = arr(&mut h, &[8]);
        assert_ne!(next, fresh);
    }
}
