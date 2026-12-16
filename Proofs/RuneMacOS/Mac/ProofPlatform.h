#ifndef PROOF_PLATFORM_H
#define PROOF_PLATFORM_H
#include <stdbool.h>
#include <stdint.h>

enum {
    ProofStatus = 1, ProofSettings, ProofDismiss, ProofAppearance,
    ProofDriveOpen, ProofDriveFiles, ProofDriveClose, ProofDriveQuit, ProofDriveCapture,
    ProofReply = 10, ProofSelection, ProofClearSelection, ProofTabExit, ProofUsefulDiff,
    ProofDocumentError, ProofDeferred, ProofDriveConversation, ProofDriveReplace, ProofDriveReview,
};
enum { ProofDashboard = 1, ProofPreferences, ProofViewer };
enum { ProofConversation = 1, ProofFiles };
typedef void (*ProofAction)(int, int, uint64_t, int, int, int, int);
typedef struct {
    double x, y;
    bool valid;
} ProofAnchor;

void proof_install_status_item(ProofAction action);
void proof_remove_status_item(void);
void proof_enable_rune_document_tab_handoff(void);
ProofAnchor proof_dashboard_anchor(double width, double height);
void proof_watch_window(void *view, int role);
void proof_sync_dock(bool saved);
void proof_log(const char *event);
bool proof_dark(void);
bool proof_reduce_transparency(void);

// An owned holder. The parent view is borrowed and can be null until attachment.
void *proof_make_document(int kind, uint64_t revision, ProofAction action);
void *proof_document_view(void *document);
void proof_attach_document(void *document, void *parent);
void proof_hold_document_callback(void *document);
void proof_release_document(void *document);
void proof_capture_document(void *document);

#endif
