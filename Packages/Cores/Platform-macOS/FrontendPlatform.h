#ifndef GH_FRONTEND_PLATFORM_H
#define GH_FRONTEND_PLATFORM_H

#include <stdbool.h>
#include <stdint.h>

void gh_macos_frontend_run(uint64_t backend, const char *settings_path);
void gh_macos_copy_rich(const char *pasteboard, const char *text, const char *html);
void gh_macos_install(void (*event)(int32_t));
void gh_macos_watch(void *view, bool dashboard);
void gh_macos_tab_viewer(void *view);
double gh_macos_tab_bar_height(void *view);
bool gh_macos_dashboard(void *view, bool show, double height, bool restore_focus);
void gh_macos_resize_dashboard(void *view, double height);
bool gh_macos_visible(void *view);
void gh_macos_show_settings(void *view);
void gh_macos_activate_settings(void *view);
void gh_macos_set_dock(bool visible);
uint32_t gh_macos_appearance(void);
void gh_macos_open_url(const char *url);
int32_t gh_macos_compare_names(const char *left, const char *right);
void gh_macos_set_login(bool enabled);

#endif
