/* What `libwayland-client.so.0` has to know of the protocols that it does not have itself: for each interface
   its requests and events in their order, and what they are called with, as `wayland-scanner` would write
   it. Also the numbers of the requests that are used, and those of the library.

   In a signature a number says since which version something is there, `?` that it can be NULL, and
   n is a new object, o an object, i and u are numbers, f is one in 1/256, s a text, a an array, h a file. */
typedef struct way_interface way_interface;
typedef struct { const char* name, *signature; const way_interface* const* types; } way_message;
struct way_interface { const char* name; int version, request_count; const way_message* requests; int event_count; const way_message* events; };
typedef struct { size_t size, room; void* data; } way_array;

/* The library asks which interface an argument has only where an event makes an object. Nothing is said elsewhere. */
static const way_interface* const way_any[8];
#define M(name, signature) { name, signature, way_any }
#define WAY(id, version, requests, events) \
    static const way_interface id = { #id, version, sizeof requests / sizeof *requests, requests, sizeof events / sizeof *events, events };
#define WAY_SILENT(id, version, requests) static const way_interface id = { #id, version, sizeof requests / sizeof *requests, requests, 0, NULL };

/* ---- In the library. */
enum { DISPLAY_SYNC, DISPLAY_GET_REGISTRY };
enum { REGISTRY_BIND };
enum { COMPOSITOR_CREATE_SURFACE, COMPOSITOR_CREATE_REGION };
enum { SHM_CREATE_POOL };
enum { POOL_CREATE_BUFFER, POOL_DESTROY };
enum { BUFFER_DESTROY };
enum { OFFER_ACCEPT, OFFER_RECEIVE, OFFER_DESTROY, OFFER_FINISH, OFFER_SET_ACTIONS };
enum { SOURCE_OFFER, SOURCE_DESTROY };
enum { DEVICE_START_DRAG, DEVICE_SET_SELECTION };
enum { DEVICES_CREATE_SOURCE, DEVICES_GET_DEVICE };
enum { SURFACE_DESTROY, SURFACE_ATTACH, SURFACE_DAMAGE, SURFACE_FRAME, SURFACE_SET_OPAQUE_REGION, SURFACE_SET_INPUT_REGION, SURFACE_COMMIT, SURFACE_SET_BUFFER_TRANSFORM, SURFACE_SET_BUFFER_SCALE };
enum { SEAT_GET_POINTER, SEAT_GET_KEYBOARD, SEAT_GET_TOUCH };
enum { POINTER_SET_CURSOR, POINTER_RELEASE };
enum { REGION_DESTROY, REGION_ADD };
enum { SUBCOMPOSITOR_DESTROY, SUBCOMPOSITOR_GET_SUBSURFACE };
enum { SUBSURFACE_DESTROY, SUBSURFACE_SET_POSITION, SUBSURFACE_PLACE_ABOVE, SUBSURFACE_PLACE_BELOW, SUBSURFACE_SET_SYNC, SUBSURFACE_SET_DESYNC };

/* ---- xdg-shell: windows and menus. */
enum { SHELL_DESTROY, SHELL_CREATE_POSITIONER, SHELL_GET_SURFACE, SHELL_PONG };
static const way_message way_shell_requests[] = { M("destroy", ""), M("create_positioner", "n"), M("get_xdg_surface", "no"), M("pong", "u") };
static const way_message way_shell_events[] = { M("ping", "u") };
WAY(xdg_wm_base, 6, way_shell_requests, way_shell_events)

enum { PLACE_DESTROY, PLACE_SET_SIZE, PLACE_SET_ANCHOR_RECT, PLACE_SET_ANCHOR, PLACE_SET_GRAVITY, PLACE_SET_ADJUSTMENT, PLACE_SET_OFFSET };
static const way_message way_place_requests[] = { M("destroy", ""), M("set_size", "ii"), M("set_anchor_rect", "iiii"), M("set_anchor", "u"), M("set_gravity", "u"), M("set_constraint_adjustment", "u"),
    M("set_offset", "ii"), M("set_reactive", "3"), M("set_parent_size", "3ii"), M("set_parent_configure", "3u") };
WAY_SILENT(xdg_positioner, 6, way_place_requests)

enum { XDG_DESTROY, XDG_GET_TOPLEVEL, XDG_GET_POPUP, XDG_SET_GEOMETRY, XDG_ACK };
static const way_message way_xdg_requests[] = { M("destroy", ""), M("get_toplevel", "n"), M("get_popup", "n?oo"), M("set_window_geometry", "iiii"), M("ack_configure", "u") };
static const way_message way_xdg_events[] = { M("configure", "u") };
WAY(xdg_surface, 6, way_xdg_requests, way_xdg_events)

enum { TOP_DESTROY, TOP_SET_PARENT, TOP_SET_TITLE, TOP_SET_APP_ID, TOP_SHOW_MENU, TOP_MOVE, TOP_RESIZE, TOP_SET_MAX_SIZE, TOP_SET_MIN_SIZE, TOP_SET_MAXIMIZED, TOP_UNSET_MAXIMIZED, TOP_SET_FULLSCREEN, TOP_UNSET_FULLSCREEN, TOP_SET_MINIMIZED };
static const way_message way_top_requests[] = { M("destroy", ""), M("set_parent", "?o"), M("set_title", "s"), M("set_app_id", "s"), M("show_window_menu", "ouii"), M("move", "ou"), M("resize", "ouu"),
    M("set_max_size", "ii"), M("set_min_size", "ii"), M("set_maximized", ""), M("unset_maximized", ""), M("set_fullscreen", "?o"), M("unset_fullscreen", ""), M("set_minimized", "") };
static const way_message way_top_events[] = { M("configure", "iia"), M("close", ""), M("configure_bounds", "4ii"), M("wm_capabilities", "5a") };
WAY(xdg_toplevel, 6, way_top_requests, way_top_events)

enum { POPUP_DESTROY, POPUP_GRAB };
static const way_message way_popup_requests[] = { M("destroy", ""), M("grab", "ou"), M("reposition", "3ou") };
static const way_message way_popup_events[] = { M("configure", "iiii"), M("popup_done", ""), M("repositioned", "3u") };
WAY(xdg_popup, 6, way_popup_requests, way_popup_events)

/* ---- Who draws the title bar. */
enum { DECORATIONS_DESTROY, DECORATIONS_GET };
static const way_message way_decorations_requests[] = { M("destroy", ""), M("get_toplevel_decoration", "no") };
WAY_SILENT(zxdg_decoration_manager_v1, 1, way_decorations_requests)
enum { DECORATION_DESTROY, DECORATION_SET_MODE };
static const way_message way_decoration_requests[] = { M("destroy", ""), M("set_mode", "u"), M("unset_mode", "") };
static const way_message way_decoration_events[] = { M("configure", "u") };
WAY(zxdg_toplevel_decoration_v1, 1, way_decoration_requests, way_decoration_events)

/* ---- Pictures of another size than what they are shown in, and how many pixels a point has. */
enum { VIEWPORTER_DESTROY, VIEWPORTER_GET };
static const way_message way_viewporter_requests[] = { M("destroy", ""), M("get_viewport", "no") };
WAY_SILENT(wp_viewporter, 1, way_viewporter_requests)
enum { VIEWPORT_DESTROY, VIEWPORT_SET_SOURCE, VIEWPORT_SET_DESTINATION };
static const way_message way_viewport_requests[] = { M("destroy", ""), M("set_source", "ffff"), M("set_destination", "ii") };
WAY_SILENT(wp_viewport, 1, way_viewport_requests)
enum { FRACTIONS_DESTROY, FRACTIONS_GET };
static const way_message way_fractions_requests[] = { M("destroy", ""), M("get_fractional_scale", "no") };
WAY_SILENT(wp_fractional_scale_manager_v1, 1, way_fractions_requests)
enum { FRACTION_DESTROY };
static const way_message way_fraction_requests[] = { M("destroy", "") };
static const way_message way_fraction_events[] = { M("preferred_scale", "u") };
WAY(wp_fractional_scale_v1, 1, way_fraction_requests, way_fraction_events)

/* ---- Input methods. */
enum { INPUTS_DESTROY, INPUTS_GET };
static const way_message way_inputs_requests[] = { M("destroy", ""), M("get_text_input", "no") };
WAY_SILENT(zwp_text_input_manager_v3, 1, way_inputs_requests)
enum { INPUT_DESTROY, INPUT_ENABLE, INPUT_DISABLE, INPUT_SET_SURROUNDING, INPUT_SET_CAUSE, INPUT_SET_CONTENT, INPUT_SET_RECTANGLE, INPUT_COMMIT };
static const way_message way_input_requests[] = { M("destroy", ""), M("enable", ""), M("disable", ""), M("set_surrounding_text", "sii"), M("set_text_change_cause", "u"), M("set_content_type", "uu"),
    M("set_cursor_rectangle", "iiii"), M("commit", "") };
static const way_message way_input_events[] = { M("enter", "o"), M("leave", "o"), M("preedit_string", "?sii"), M("commit_string", "?s"), M("delete_surrounding_text", "uu"), M("done", "u") };
WAY(zwp_text_input_v3, 1, way_input_requests, way_input_events)

/* ---- What is selected with the mouse. The numbers of these are others than those of the clipboard. */
enum { PRIMARY_OFFER_RECEIVE, PRIMARY_OFFER_DESTROY };
static const way_message way_primary_offer_requests[] = { M("receive", "sh"), M("destroy", "") };
static const way_message way_primary_offer_events[] = { M("offer", "s") };
WAY(zwp_primary_selection_offer_v1, 1, way_primary_offer_requests, way_primary_offer_events)
static const way_interface* const way_primary_offer_type[] = { &zwp_primary_selection_offer_v1 };
enum { PRIMARY_SOURCE_OFFER, PRIMARY_SOURCE_DESTROY };
static const way_message way_primary_source_requests[] = { M("offer", "s"), M("destroy", "") };
static const way_message way_primary_source_events[] = { M("send", "sh"), M("cancelled", "") };
WAY(zwp_primary_selection_source_v1, 1, way_primary_source_requests, way_primary_source_events)
enum { PRIMARY_DEVICE_SET_SELECTION };
static const way_message way_primary_device_requests[] = { M("set_selection", "?ou"), M("destroy", "") };
static const way_message way_primary_device_events[] = { { "data_offer", "n", way_primary_offer_type }, M("selection", "?o") };
WAY(zwp_primary_selection_device_v1, 1, way_primary_device_requests, way_primary_device_events)
enum { PRIMARIES_CREATE_SOURCE, PRIMARIES_GET_DEVICE };
static const way_message way_primaries_requests[] = { M("create_source", "n"), M("get_device", "no"), M("destroy", "") };
WAY_SILENT(zwp_primary_selection_device_manager_v1, 1, way_primaries_requests)

/* ---- Pointers by their name. */
enum { SHAPES_DESTROY, SHAPES_GET_POINTER };
static const way_message way_shapes_requests[] = { M("destroy", ""), M("get_pointer", "no"), M("get_tablet_tool_v2", "no") };
WAY_SILENT(wp_cursor_shape_manager_v1, 1, way_shapes_requests)
enum { SHAPE_DESTROY, SHAPE_SET };
static const way_message way_shape_requests[] = { M("destroy", ""), M("set_shape", "uu") };
WAY_SILENT(wp_cursor_shape_device_v1, 1, way_shape_requests)

/* ---- A name for the window that other programs can use, and the window that comes to the front when it begins. */
enum { EXPORTER_DESTROY, EXPORTER_EXPORT };
static const way_message way_exporter_requests[] = { M("destroy", ""), M("export_toplevel", "no") };
WAY_SILENT(zxdg_exporter_v2, 1, way_exporter_requests)
enum { EXPORTED_DESTROY };
static const way_message way_exported_requests[] = { M("destroy", "") };
static const way_message way_exported_events[] = { M("handle", "s") };
WAY(zxdg_exported_v2, 1, way_exported_requests, way_exported_events)
enum { TOKEN_SET_SERIAL, TOKEN_SET_APP_ID, TOKEN_SET_SURFACE, TOKEN_COMMIT, TOKEN_DESTROY };
static const way_message way_token_requests[] = { M("set_serial", "uo"), M("set_app_id", "s"), M("set_surface", "o"), M("commit", ""), M("destroy", "") };
static const way_message way_token_events[] = { M("done", "s") };
WAY(xdg_activation_token_v1, 1, way_token_requests, way_token_events)
enum { ACTIVATION_DESTROY, ACTIVATION_GET_TOKEN, ACTIVATION_ACTIVATE };
static const way_message way_activation_requests[] = { M("destroy", ""), M("get_activation_token", "n"), M("activate", "so") };
WAY_SILENT(xdg_activation_v1, 1, way_activation_requests)

/* ---- What is behind the window, blurred: the common way, and that of older KDE. */
enum { EFFECTS_DESTROY, EFFECTS_GET };
static const way_message way_effects_requests[] = { M("destroy", ""), M("get_background_effect", "no") };
static const way_message way_effects_events[] = { M("capabilities", "u") };
WAY(ext_background_effect_manager_v1, 1, way_effects_requests, way_effects_events)
enum { EFFECT_DESTROY, EFFECT_SET_BLUR };
static const way_message way_effect_requests[] = { M("destroy", ""), M("set_blur_region", "?o") };
WAY_SILENT(ext_background_effect_surface_v1, 1, way_effect_requests)
enum { BLURS_CREATE, BLURS_UNSET };
static const way_message way_blurs_requests[] = { M("create", "no"), M("unset", "o") };
WAY_SILENT(org_kde_kwin_blur_manager, 1, way_blurs_requests)
enum { BLUR_COMMIT, BLUR_SET_REGION, BLUR_RELEASE };
static const way_message way_blur_requests[] = { M("commit", ""), M("set_region", "?o"), M("release", "") };
WAY_SILENT(org_kde_kwin_blur, 1, way_blur_requests)
#undef M
#undef WAY
#undef WAY_SILENT
