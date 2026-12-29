use std::{
	collections::BTreeMap,
	num::NonZeroU32,
	ops::{Index, IndexMut},
};

use rustc_hash::FxHashMap;

use crate::{Widget, WidgetId, WidgetKey, WidgetKeyHash, prelude::Wf};

pub struct WidgetTree {
	widgets: Vec<Widget>,
	first_freed: Option<WidgetId>,
	keys: FxHashMap<WidgetKeyHash, WidgetId>,
}

impl WidgetTree {
	/// ID of the root widget, the entry point from which everything is laid out, checked for interactions and drawn.
	pub const ROOT_WIDGET: WidgetId = WidgetId(NonZeroU32::MIN);

	pub fn new() -> Self {
		Self {
			widgets: vec![Widget::default()],
			first_freed: None,
			keys: FxHashMap::default(),
		}
	}

	pub(crate) fn build(&mut self, key: WidgetKey) -> WidgetId {
		match self.keys.get(&key.hash()) {
			Some(&id) => id,
			None => {
				let id;
				if let Some(first_freed) = self.first_freed {
					id = first_freed;
					let next = self[first_freed].next;
					self.first_freed = next;
				} else {
					// SAFETY: the widgets array is never empty (the first element is a dummy to offset everything else).
					// Therefore the index will never be 0.
					id = unsafe { Self::id_from_index(self.widgets.len() as u32) };
					self.widgets.push(Widget::default());
				}
				self.keys.insert(key.hash(), id);
				id
			}
		}
	}

	pub fn clear(&mut self) {
		// Explicitly reallocate the vec in this case to reset the capacity
		self.widgets = vec![Widget::default()];
		self.first_freed = None;
		self.keys.clear();
	}

	#[must_use]
	pub fn get(&self, wid: WidgetId) -> Option<&Widget> {
		self.widgets.get(wid.0.get() as usize)
	}

	#[must_use]
	pub fn get_mut(&mut self, wid: WidgetId) -> Option<&mut Widget> {
		self.widgets.get_mut(wid.0.get() as usize)
	}

	#[must_use]
	pub fn get_id_from_key_hash(&self, wkh: WidgetKeyHash) -> Option<WidgetId> {
		self.keys.get(&wkh).copied()
	}

	#[must_use]
	pub fn get_from_key_hash(&self, wkh: WidgetKeyHash) -> Option<&Widget> {
		self.get(self.get_id_from_key_hash(wkh)?)
	}

	#[must_use]
	pub fn get_from_key_hash_mut(&mut self, wkh: WidgetKeyHash) -> Option<&mut Widget> {
		self.get_mut(self.get_id_from_key_hash(wkh)?)
	}

	pub fn iter_ids(&self) -> impl Iterator<Item = WidgetId> + use<> {
		(1..(self.widgets.len() as u32 - 1)).map(|idx| unsafe { Self::id_from_index(idx) })
	}

	pub fn iter(&self) -> impl Iterator<Item = &Widget> {
		self.widgets.iter().skip(1)
	}

	pub fn iter_mut(&mut self) -> impl Iterator<Item = &mut Widget> {
		self.widgets.iter_mut().skip(1)
	}

	/// Do a depth-first traversal of the widget tree from the specified root
	/// starting point, visiting every widget with `f`.
	pub fn depth_first_traverse_forward(
		&mut self,
		root: WidgetId,
		mut f: impl FnMut(&mut Self, WidgetId, u32) -> bool,
	) {
		self.depth_first_traverse_forward_rec(root, 0, &mut f);
	}

	fn depth_first_traverse_forward_rec(
		&mut self,
		root: WidgetId,
		indent_level: u32,
		f: &mut impl FnMut(&mut Self, WidgetId, u32) -> bool,
	) {
		let traverse_children = f(self, root, indent_level);

		if traverse_children {
			let mut child = self[root].first_child;
			while let Some(ch) = child {
				self.depth_first_traverse_forward_rec(ch, indent_level + 1, f);
				child = self[ch].next;
			}
		}
	}

	/// Do a depth-first traversal of the widget tree from the specified root
	/// starting point, visiting every widget with `f`.
	pub fn depth_first_traverse_backward(
		&mut self,
		root: WidgetId,
		mut f: impl FnMut(&mut Self, WidgetId, u32) -> bool,
	) {
		self.depth_first_traverse_backward_rec(root, 0, &mut f);
	}

	fn depth_first_traverse_backward_rec(
		&mut self,
		root: WidgetId,
		indent_level: u32,
		f: &mut impl FnMut(&mut Self, WidgetId, u32) -> bool,
	) {
		let traverse_children = f(self, root, indent_level);

		if traverse_children {
			let mut child = self[root].first_child;
			while let Some(ch) = child {
				self.depth_first_traverse_backward_rec(ch, indent_level + 1, f);
				child = self[ch].next;
			}
		}
	}

	pub fn z_index_forward_order(&mut self, include_disabled: bool) -> Vec<WidgetId> {
		let mut z_index_map = BTreeMap::new();
		self.z_index_map_forward_rec(Self::ROOT_WIDGET, &mut z_index_map, 0, include_disabled);
		z_index_map.values().flatten().copied().collect()
	}

	fn z_index_map_forward_rec(
		&mut self,
		root: WidgetId,
		z_index_map: &mut BTreeMap<i32, Vec<WidgetId>>,
		z_index_acc: i32,
		include_disabled: bool,
	) {
		let z_index_acc = z_index_acc + self[root].props.z_index;
		z_index_map.entry(z_index_acc).or_default().push(root);

		let is_enabled = !self[root].props.flags.has(Wf::DISABLED);

		if is_enabled || include_disabled {
			let mut child = self[root].first_child;
			while let Some(ch) = child {
				self.z_index_map_forward_rec(ch, z_index_map, z_index_acc, include_disabled);
				child = self[ch].next;
			}
		}
	}

	pub fn z_index_backward_order_enclosed(&mut self) -> Vec<ZIndexEnclosure> {
		let mut z_index_map = BTreeMap::new();
		self.z_index_map_forward_enclosed_rec(Self::ROOT_WIDGET, &mut z_index_map, 0);
		let iter_forward = z_index_map.values().flatten().copied();
		iter_forward.rev().map(ZIndexEnclosure::invert).collect()
	}

	pub fn z_index_forward_order_enclosed(&mut self) -> Vec<ZIndexEnclosure> {
		let mut z_index_map = BTreeMap::new();
		self.z_index_map_forward_enclosed_rec(Self::ROOT_WIDGET, &mut z_index_map, 0);
		z_index_map.values().flatten().copied().collect()
	}

	fn z_index_map_forward_enclosed_rec(
		&mut self,
		root: WidgetId,
		z_index_map: &mut BTreeMap<i32, Vec<ZIndexEnclosure>>,
		z_index_acc: i32,
	) {
		let z_index_acc = z_index_acc + self[root].props.z_index;
		(z_index_map.entry(z_index_acc).or_default()).push(ZIndexEnclosure::Open(root));

		let mut child = self[root].first_child;
		while let Some(ch) = child {
			self.z_index_map_forward_enclosed_rec(ch, z_index_map, z_index_acc);
			child = self[ch].next;
		}

		(z_index_map.entry(z_index_acc).or_default()).push(ZIndexEnclosure::Closed(root));
	}

	pub(crate) fn free_widget(&mut self, wid: WidgetId) {
		let w = &mut self.widgets[wid.0.get() as usize];
		self.keys.remove(&w.key.hash());

		*w = Widget::default();
		w.freed = true;
		w.next = self.first_freed;

		if let Some(first_freed) = self.first_freed {
			self[first_freed].prev = Some(wid);
		}
		self.first_freed = Some(wid);
	}

	pub fn as_slice(&self) -> &[Widget] {
		self.widgets.as_slice()
	}

	/// # SAFETY
	///
	/// This is UB if `index == 0`. Just don't do that.
	const unsafe fn id_from_index(index: u32) -> WidgetId {
		// SAFETY: The system cannot access more memory than usize, therefore a usize bound to a number of items cannot overflow.
		WidgetId(unsafe { NonZeroU32::new_unchecked(index) })
	}
}

#[derive(Debug, Clone, Copy)]
pub enum ZIndexEnclosure {
	Open(WidgetId),
	Closed(WidgetId),
}

impl ZIndexEnclosure {
	pub const fn invert(self) -> Self {
		match self {
			Self::Closed(wid) => Self::Open(wid),
			Self::Open(wid) => Self::Closed(wid),
		}
	}
}

impl Index<WidgetId> for WidgetTree {
	type Output = Widget;

	fn index(&self, index: WidgetId) -> &Self::Output {
		self.get(index).unwrap()
	}
}

impl IndexMut<WidgetId> for WidgetTree {
	fn index_mut(&mut self, index: WidgetId) -> &mut Self::Output {
		self.get_mut(index).unwrap()
	}
}

impl Index<WidgetKeyHash> for WidgetTree {
	type Output = Widget;

	fn index(&self, index: WidgetKeyHash) -> &Self::Output {
		self.get_from_key_hash(index).unwrap()
	}
}

impl IndexMut<WidgetKeyHash> for WidgetTree {
	fn index_mut(&mut self, index: WidgetKeyHash) -> &mut Self::Output {
		self.get_from_key_hash_mut(index).unwrap()
	}
}
