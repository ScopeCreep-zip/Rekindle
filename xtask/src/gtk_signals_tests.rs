use super::scan;

#[test]
fn follows_signal_helpers_and_stops_at_the_idle_callback() {
    let file = syn::parse_quote! {
        fn connect() {
            widget.connect_unmap(move |_| suspend(&state));
            widget.connect_size_allocate(move |_, _| queue(&state));
            dialog.connect_response(move |_, _| window.destroy());
        }
        fn suspend(state: &State) {
            state.suspended.set(true);
            sample(state);
        }
        fn sample(state: &State) {
            state.target.gtk_window();
        }
        fn queue(state: &State) {
            glib::idle_add_local_once(move || sample(state));
        }
    };
    assert_eq!(scan(&file), ["gtk_window", "destroy"]);
}
