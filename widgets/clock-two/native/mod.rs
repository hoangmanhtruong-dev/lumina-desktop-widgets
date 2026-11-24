pub(crate) mod package {
    use crate::widget_packages::{NativeDefinition, WidgetHost};

    pub(crate) fn definition() -> NativeDefinition {
        NativeDefinition {
            id: "clock-two",
            factory: |root, glass, inspect, smoke| unsafe {
                crate::clock::Host::create_instance(root, glass, inspect, smoke, true)
                    .map(|host| Box::new(host) as Box<dyn WidgetHost>)
            },
            should_open: crate::clock::secondary_should_open,
        }
    }
}
