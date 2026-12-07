/* ANGI Web smoke verifier. Uses a fresh WPE WebKit session against a local preview. */
#include <wpe/webkit.h>
#include <wpe/wpe-platform.h>
#include <wpe/headless/wpe-headless.h>
#include <stdio.h>
#include <string.h>
#include <unistd.h>

typedef struct {
    GMainLoop *loop;
    const char *script;
    int port;
    int status;
    gboolean started;
} Smoke;

static void finish(Smoke *smoke, int status, const char *detail)
{
    if (!g_main_loop_is_running(smoke->loop)) return;
    smoke->status = status;
    if (detail) {
        g_autofree char *line = g_strndup(detail, strcspn(detail, "\r\n"));
        g_print("ANGI_WEB_SMOKE: %s\n", line);
    }
    g_main_loop_quit(smoke->loop);
}

static gboolean deadline(gpointer data)
{
    finish(data, 1, "ANGI Web timed out while loading the preview or checking its script.");
    return G_SOURCE_REMOVE;
}

static void evaluated(GObject *object, GAsyncResult *result, gpointer data)
{
    g_autoptr(GError) error = NULL;
    g_autoptr(JSCValue) value = webkit_web_view_call_async_javascript_function_finish(
        WEBKIT_WEB_VIEW(object), result, &error);
    if (error) {
        finish(data, 1, error->message);
    } else if (value && jsc_value_is_boolean(value) && jsc_value_to_boolean(value)) {
        finish(data, 0, NULL);
    } else {
        g_autofree char *description = value && jsc_value_is_string(value) ? jsc_value_to_string(value) : NULL;
        finish(data, 1, description ?: "The project smoke script did not return true.");
    }
}

static gboolean local_preview(GUri *uri)
{
    return uri && !g_strcmp0(g_uri_get_scheme(uri), "http")
        && !g_strcmp0(g_uri_get_host(uri), "127.0.0.1")
        && g_uri_get_port(uri) > 0 && !g_uri_get_userinfo(uri);
}

static void loaded(WebKitWebView *view, WebKitLoadEvent event, Smoke *smoke)
{
    if (event != WEBKIT_LOAD_FINISHED || smoke->started) return;
    const char *location = webkit_web_view_get_uri(view);
    g_autoptr(GUri) uri = location ? g_uri_parse(location, G_URI_FLAGS_NONE, NULL) : NULL;
    if (!local_preview(uri) || g_uri_get_port(uri) != smoke->port) {
        finish(smoke, 1, "The preview left its local origin.");
        return;
    }
    smoke->started = TRUE;
    webkit_web_view_call_async_javascript_function(view, smoke->script, -1,
        NULL, NULL, NULL, NULL, evaluated, smoke);
}

static gboolean load_failed(WebKitWebView *view, WebKitLoadEvent event, const char *uri,
    GError *error, Smoke *smoke)
{
    (void)view;
    (void)event;
    (void)uri;
    finish(smoke, 1, error->message);
    return TRUE;
}

static void terminated(WebKitWebView *view, WebKitWebProcessTerminationReason reason, Smoke *smoke)
{
    (void)view;
    (void)reason;
    finish(smoke, 2, "The ANGI Web content process stopped.");
}

static guint dimension(const char *text, guint limit)
{
    char *end = NULL;
    guint64 value = g_ascii_strtoull(text, &end, 10);
    return *text && !*end && value > 0 && value <= limit ? (guint)value : 0;
}

int main(int argc, char **argv)
{
    g_set_prgname("agx-web-smoke");
    g_set_application_name("ANGI Web");
    if (argc != 4 || !geteuid()) return 2;
    guint width = dimension(argv[2], 4096), height = dimension(argv[3], 2160);
    g_autoptr(GUri) uri = g_uri_parse(argv[1], G_URI_FLAGS_NONE, NULL);
    if (!width || !height || !local_preview(uri)) return 2;

    char input[65537];
    size_t bytes = fread(input, 1, sizeof(input), stdin);
    if (!bytes || bytes >= sizeof(input) || ferror(stdin)) return 2;
    input[bytes] = '\0';

    g_unsetenv("WEBKIT_INSPECTOR_SERVER");
    g_unsetenv("WEBKIT_INSPECTOR_HTTP_SERVER");
    g_autoptr(GError) error = NULL;
    g_autoptr(WPEDisplay) display = wpe_display_headless_new();
    if (!wpe_display_connect(display, &error)) {
        g_printerr("Could not start ANGI Web: %s\n", error->message);
        return 2;
    }
    g_autoptr(WebKitWebContext) context = webkit_web_context_new();
    g_autoptr(WebKitNetworkSession) session = webkit_network_session_new_ephemeral();
    g_autoptr(WebKitWebView) web = g_object_new(WEBKIT_TYPE_WEB_VIEW, "display", display,
        "web-context", context, "network-session", session, NULL);
    WPEView *view = webkit_web_view_get_wpe_view(web);
    g_autoptr(WPEToplevel) toplevel = wpe_display_create_toplevel(display, 1);
    if (!view || !toplevel) return 2;
    wpe_view_set_toplevel(view, toplevel);
    wpe_toplevel_resize(toplevel, width, height);
    wpe_view_set_visible(view, TRUE);
    wpe_view_map(view);

    g_autoptr(WebKitUserScript) monitor = webkit_user_script_new(
        "window.__angiSmokeError = '';"
        "window.addEventListener('error', e => { if (e.message) window.__angiSmokeError ||= e.message; });"
        "window.addEventListener('unhandledrejection', e => { window.__angiSmokeError ||= String(e.reason); });",
        WEBKIT_USER_CONTENT_INJECT_TOP_FRAME, WEBKIT_USER_SCRIPT_INJECT_AT_DOCUMENT_START, NULL, NULL);
    webkit_user_content_manager_add_script(webkit_web_view_get_user_content_manager(web), monitor);
    g_autoptr(GMainLoop) loop = g_main_loop_new(NULL, FALSE);
    Smoke smoke = {.loop=loop, .script=input, .port=g_uri_get_port(uri), .status=2};
    g_signal_connect(web, "load-changed", G_CALLBACK(loaded), &smoke);
    g_signal_connect(web, "load-failed", G_CALLBACK(load_failed), &smoke);
    g_signal_connect(web, "web-process-terminated", G_CALLBACK(terminated), &smoke);
    guint timeout = g_timeout_add_seconds(18, deadline, &smoke);
    webkit_web_view_load_uri(web, argv[1]);
    g_main_loop_run(loop);
    if (g_main_context_find_source_by_id(NULL, timeout)) g_source_remove(timeout);
    g_signal_handlers_disconnect_by_data(web, &smoke);
    return smoke.status;
}
