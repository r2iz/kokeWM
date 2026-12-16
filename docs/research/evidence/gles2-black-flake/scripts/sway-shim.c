// SPDX-License-Identifier: GPL-3.0-or-later
// FLAKE EXPERIMENT (scratch only): logs the scene damage ring around every
// wlr_scene_output_build_state call of sway (LD_PRELOAD into a capability-free copy).
#define _GNU_SOURCE
#include <dlfcn.h>
#include <stdbool.h>
#include <stdio.h>
#include <time.h>
#include <pixman.h>
#include <wayland-server-core.h>
#include <wlr/types/wlr_output.h>
#include <wlr/types/wlr_damage_ring.h>
#include <wlr/types/wlr_scene.h>
#include <wlr/types/wlr_buffer.h>

static struct timespec t0;
__attribute__((constructor)) static void shim_init(void) { clock_gettime(CLOCK_MONOTONIC, &t0); }
static double now_ms(void) {
	struct timespec t; clock_gettime(CLOCK_MONOTONIC, &t);
	return (t.tv_sec - t0.tv_sec) * 1e3 + (t.tv_nsec - t0.tv_nsec) / 1e6;
}
static void region(const char *name, const pixman_region32_t *r) {
	const pixman_box32_t *e = pixman_region32_extents((pixman_region32_t *)r);
	int n = pixman_region32_n_rects((pixman_region32_t *)r);
	if (n == 0) fprintf(stderr, " %s=empty", name);
	else fprintf(stderr, " %s=%d:[%d,%d..%d,%d]", name, n, e->x1, e->y1, e->x2, e->y2);
}

bool wlr_scene_output_build_state(struct wlr_scene_output *so, struct wlr_output_state *state,
		const struct wlr_scene_output_state_options *opts) {
	static bool (*real)(struct wlr_scene_output *, struct wlr_output_state *,
		const struct wlr_scene_output_state_options *);
	if (!real) real = dlsym(RTLD_NEXT, "wlr_scene_output_build_state");
	fprintf(stderr, "[SHIM %9.3f] build begin locks=%d", now_ms(), so->output->attach_render_locks);
	region("current", &so->damage_ring.current);
	struct wlr_damage_ring_buffer *e;
	int i = 0;
	wl_list_for_each(e, &so->damage_ring.WLR_PRIVATE.buffers, link) {
		fprintf(stderr, " e%d=%p", i++, (void *)e->buffer);
		region("d", &e->damage);
	}
	fprintf(stderr, "\n");
	bool ok = real(so, state, opts);
	fprintf(stderr, "[SHIM %9.3f] build end ok=%d buffer=%p %dx%d committed=%#x", now_ms(), ok,
		(void *)state->buffer, state->buffer ? state->buffer->width : 0,
		state->buffer ? state->buffer->height : 0, state->committed);
	if (state->committed & WLR_OUTPUT_STATE_DAMAGE) region("state_damage", &state->damage);
	region("current_after", &so->damage_ring.current);
	fprintf(stderr, "\n");
	return ok;
}
