import Foundation

public enum LAPolicy: Sendable {
    case deviceOwnerAuthentication, deviceOwnerAuthenticationWithBiometrics
}

public enum LABiometryType: Sendable {
    case none, faceID, touchID, opticID
}

/// Un appareil sans code : rien à demander.
open class LAContext {
    public init() {}

    public var interactionNotAllowed = false
    public var localizedCancelTitle: String?
    public var biometryType: LABiometryType { .none }

    public func canEvaluatePolicy(_ policy: LAPolicy, error: UnsafeMutablePointer<NSError?>?) -> Bool { false }
    public func evaluatePolicy(_ policy: LAPolicy, localizedReason: String) async throws -> Bool { false }
    public func invalidate() {}
}
