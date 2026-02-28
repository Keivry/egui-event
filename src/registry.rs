use {
    crate::{
        Event,
        events::{AnyEvents, Events},
    },
    std::{any::{TypeId, type_name}, collections::HashMap},
};

pub struct EventRegistry {
    storages: HashMap<TypeId, Box<dyn AnyEvents>>,
}

impl Default for EventRegistry {
    fn default() -> Self { Self::new() }
}

impl EventRegistry {
    pub fn new() -> Self {
        Self {
            storages: HashMap::new(),
        }
    }

    pub fn register_event<E: Event>(&mut self) {
        self.storages
            .entry(TypeId::of::<E>())
            .or_insert_with(|| Box::new(Events::<E>::new()));
    }

    pub fn send<E: Event>(&mut self, event: E) {
        self.register_event::<E>();

        if let Some(storage) = self.get_storage_mut::<E>() {
            storage.send(event);
        }
    }

    pub fn events<E: Event>(&self) -> &Events<E> {
        self.try_events().unwrap_or_else(|| panic!("Event type '{}' not registered", type_name::<E>()))
    }

    pub fn events_mut<E: Event>(&mut self) -> &mut Events<E> {
        self.try_events_mut().unwrap_or_else(|| panic!("Event type '{}' not registered", type_name::<E>()))
    }

    pub fn try_events<E: Event>(&self) -> Option<&Events<E>> { self.get_storage::<E>() }

    pub fn try_events_mut<E: Event>(&mut self) -> Option<&mut Events<E>> {
        self.get_storage_mut::<E>()
    }

    pub fn update(&mut self) {
        for storage in self.storages.values_mut() {
            storage.update();
        }
    }

    pub fn clear<E: Event>(&mut self) {
        if let Some(storage) = self.get_storage_mut::<E>() {
            storage.clear();
        }
    }

    pub fn clear_all(&mut self) {
        for storage in self.storages.values_mut() {
            storage.clear();
        }
    }

    pub fn contains<E: Event>(&self) -> bool { self.storages.contains_key(&TypeId::of::<E>()) }

    fn get_storage<E: Event>(&self) -> Option<&Events<E>> {
        self.storages
            .get(&TypeId::of::<E>())?
            .as_any()
            .downcast_ref::<Events<E>>()
    }

    fn get_storage_mut<E: Event>(&mut self) -> Option<&mut Events<E>> {
        self.storages
            .get_mut(&TypeId::of::<E>())?
            .as_any_mut()
            .downcast_mut::<Events<E>>()
    }
}
