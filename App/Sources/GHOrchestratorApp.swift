import AppKit
import GHOrchestratorCore
import SwiftUI

#if !XPC_TRANSPORT_PROOF && !RUST_BACKEND_FIXTURE_APP && !RUST_ADMISSION_TEST_APP
@main
#endif
struct GHOrchestratorApp: App {
    @State private var controller: AppController
    private let settingsWindowMenuVisibilityController: SettingsWindowMenuVisibilityController
    private let menuBarPopoverPresenter: MenuBarPopoverPresenter

    init() {
        let applicationIconController = ApplicationIconController()
#if BACKEND_NATIVE_PROBE
        let probe = BackendNativeProbe.launch()
        let controller = probe.makeController(applicationIconController: applicationIconController)
#elseif RUST_ONLY_BACKEND
        let controller = AppController(applicationIconController: applicationIconController)
#else
        let controller = AppController(
            backendSelection: BackendLaunchSelection.forLaunch(), dashboardEngine: .forLaunch(),
            applicationIconController: applicationIconController
        )
#endif

        _controller = State(initialValue: controller)
        self.settingsWindowMenuVisibilityController = SettingsWindowMenuVisibilityController()
        self.menuBarPopoverPresenter = MenuBarPopoverPresenter(
            controller: controller,
            softwareUpdateModel: controller.softwareUpdateModel,
            applicationIconController: applicationIconController
        )
#if BACKEND_NATIVE_PROBE
        probe.start(controller: controller, menu: menuBarPopoverPresenter)
#endif
    }

    var body: some Scene {
        Settings {
            SettingsWindowView(
                model: controller.settingsModel,
                softwareUpdateModel: controller.softwareUpdateModel,
                requestLogModel: controller.requestLogModel,
                menuVisibilityController: settingsWindowMenuVisibilityController,
                onSettingsWindowVisibilityChange: { isVisible in
                    controller.setSettingsWindowVisible(isVisible)
                }
            )
        }
        .defaultSize(width: 820, height: 620)
        .windowStyle(.hiddenTitleBar)
        .windowResizability(.contentSize)
        .commands {
            SettingsWindowCommands(
                dashboardModel: controller.dashboardModel,
                softwareUpdateModel: controller.softwareUpdateModel
            )
        }
    }
}
