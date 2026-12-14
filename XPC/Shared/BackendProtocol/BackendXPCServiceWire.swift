import Foundation

/// Ordinary sealed exchanges and private session installation share this signing-gated connection.
@objc(GHOrchestratorBackendXPCServiceWire)
protocol BackendXPCServiceWire: BackendXPCWire, XPCPrivateSessionControl {}
