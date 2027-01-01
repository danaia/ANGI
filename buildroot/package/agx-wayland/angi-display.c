/* SPDX-License-Identifier: MIT */
/* Change a monitor's resolution and refresh rate while the session runs.
 *
 * ANGI Settings replaces the file named by AGX_WAYLAND_DISPLAY_REQUEST with one
 * line, "DP-1 2560x1600@60". Only modes the monitor already offers are used. */

#include <fcntl.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <unistd.h>

#include <libweston/libweston.h>

struct angi_display {
	struct weston_compositor *compositor;
	struct wl_listener destroy;
	struct wl_event_source *timer;
	struct stat observed;
	char *path;
};

static void
apply_mode(struct weston_compositor *compositor, const char *name,
	   int width, int height, int hz)
{
	struct weston_output *output;
	struct weston_mode *mode;

	wl_list_for_each(output, &compositor->output_list, link) {
		if (strcmp(output->name, name) != 0)
			continue;
		/* The DRM backend needs an entry from its own list. */
		wl_list_for_each(mode, &output->mode_list, link) {
			if (mode->width != width || mode->height != height ||
			    (int) ((mode->refresh + 500) / 1000) != hz)
				continue;
			if (mode != output->current_mode &&
			    weston_output_mode_set_native(output, mode, output->native_scale) < 0)
				break;
			weston_log("ANGI display: %s set to %dx%d at %d Hz\n",
				   name, width, height, hz);
			return;
		}
	}
	weston_log("ANGI display: %s cannot use %dx%d at %d Hz\n", name, width, height, hz);
}

static int
read_request(void *data)
{
	struct angi_display *display = data;
	char line[128], name[64], trailing;
	int fd, width, height, hz;
	struct stat status;
	ssize_t length;

	wl_event_source_timer_update(display->timer, 250);
	fd = open(display->path, O_RDONLY | O_CLOEXEC | O_NONBLOCK | O_NOFOLLOW);
	if (fd < 0)
		return 0;
	if (fstat(fd, &status) < 0 || !S_ISREG(status.st_mode) ||
	    status.st_uid != geteuid() ||
	    (status.st_ino == display->observed.st_ino &&
	     status.st_mtim.tv_sec == display->observed.st_mtim.tv_sec &&
	     status.st_mtim.tv_nsec == display->observed.st_mtim.tv_nsec)) {
		close(fd);
		return 0;
	}
	display->observed = status;
	length = read(fd, line, sizeof line - 1);
	close(fd);
	if (length <= 0)
		return 0;
	line[length] = '\0';
	if (sscanf(line, "%63s %5dx%5d@%4d %c", name, &width, &height, &hz, &trailing) == 4)
		apply_mode(display->compositor, name, width, height, hz);
	return 0;
}

static void
display_destroy(struct wl_listener *listener, void *data)
{
	struct angi_display *display = wl_container_of(listener, display, destroy);

	wl_list_remove(&display->destroy.link);
	wl_event_source_remove(display->timer);
	free(display->path);
	free(display);
}

WL_EXPORT int
wet_module_init(struct weston_compositor *compositor, int *argc, char *argv[])
{
	const char *path = getenv("AGX_WAYLAND_DISPLAY_REQUEST");
	struct angi_display *display;

	if (!path || !*path)
		return 0;
	display = calloc(1, sizeof *display);
	if (!display)
		return 0;
	display->path = strdup(path);
	display->compositor = compositor;
	display->timer = wl_event_loop_add_timer(
		wl_display_get_event_loop(compositor->wl_display), read_request, display);
	if (!display->path || !display->timer) {
		if (display->timer)
			wl_event_source_remove(display->timer);
		free(display->path);
		free(display);
		return 0;
	}
	if (!weston_compositor_add_destroy_listener_once(compositor, &display->destroy, display_destroy))
		return 0;
	wl_event_source_timer_update(display->timer, 250);
	return 0;
}
