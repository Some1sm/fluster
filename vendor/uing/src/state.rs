use std::{
	any::{Any, TypeId},
	rc::Rc,
};

use rustc_hash::FxHashMap;

use crate::{WidgetKey, WidgetKeyHash};

struct StateBlob {
	data: Rc<dyn Any>,
	last_frame: u64,
	persist: bool,
}

/// A simple widget state management abstraction.
#[derive(Default)]
pub struct UnitedStates {
	states: FxHashMap<(WidgetKeyHash, TypeId), StateBlob>,
}

impl UnitedStates {
	/// Gets the state associated with this specific type and widget key.
	pub(crate) fn use_state<T: 'static>(
		&mut self,
		current_frame: u64,
		key: WidgetKey,
		persist: bool,
		mut init: impl FnMut() -> T,
	) -> Rc<T> {
		let StateBlob { data, last_frame, .. } =
			(self.states)
				.entry((key.hash(), TypeId::of::<T>()))
				.or_insert_with(|| StateBlob {
					data: Rc::new((init)()),
					last_frame: current_frame,
					persist,
				});

		*last_frame = current_frame;
		data.clone().downcast().unwrap()
	}

	/// Sets the state's persistance if it exists, does nothing otherwise
	pub(crate) fn set_state_persist<T: 'static>(&mut self, key: WidgetKey, persist: bool) {
		if let Some(blob) = self.states.get_mut(&(key.hash(), TypeId::of::<T>())) {
			blob.persist = persist;
		}
	}

	/// Gets the state associated with this specific type and widget key, without updating its `current_frame` state.
	pub(crate) fn get_state<T: 'static>(&self, key: WidgetKey) -> Option<Rc<T>> {
		self.states
			.get(&(key.hash(), TypeId::of::<T>()))
			.map(|sb| sb.data.clone().downcast().unwrap())
	}

	pub(crate) fn free_untouched_state(&mut self, current_frame: u64) {
		let keys_to_remove = (self.states.iter())
			.filter(
				|(
					_,
					StateBlob {
						last_frame, persist, ..
					},
				)| !persist && *last_frame < current_frame,
			)
			.map(|(key, _)| *key)
			.collect::<Vec<_>>();

		for key_to_remove in keys_to_remove {
			self.states.remove(&key_to_remove);
		}
	}
}
