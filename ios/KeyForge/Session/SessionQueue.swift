import Foundation

/// La file où le cœur est appelé : un appel à la fois, jamais sur le fil principal ni sur ceux de
/// la concurrence de Swift, que ses calculs bloqueraient.
final class SessionQueue: Sendable {
    private let queue = DispatchQueue(label: "com.maxlestage.KeyForge.session", qos: .userInitiated)

    /// Exécute `body` à son tour. Une fois en file, il a lieu, même si l'appelant est annulé.
    func run<T: Sendable>(_ body: @escaping @Sendable () throws -> T) async throws -> T {
        try await withCheckedThrowingContinuation { continuation in
            queue.async { continuation.resume(with: Result(catching: body)) }
        }
    }

    /// Le même, pour ce qui ne peut pas échouer.
    func value<T: Sendable>(_ body: @escaping @Sendable () -> T) async -> T {
        await withCheckedContinuation { continuation in
            queue.async { continuation.resume(returning: body()) }
        }
    }

    /// `run`, en demandant à iOS de ne pas suspendre l'app avant la fin.
    func runToTheEnd<T: Sendable>(_ body: @escaping @Sendable () throws -> T) async throws -> T {
        let isDone = Self.stayAwake()
        defer { isDone() }
        return try await run(body)
    }

    /// Met `body` en file tout de suite : ce qui sera demandé ensuite passera après.
    func submit(_ body: @escaping @Sendable () -> Void) {
        let isDone = Self.stayAwake()
        queue.async {
            body()
            isDone()
        }
    }

    /// Demande à iOS du temps en arrière-plan, jusqu'à l'appel de la fonction rendue.
    private static func stayAwake() -> @Sendable () -> Void {
        #if os(iOS)
        let done = DispatchSemaphore(value: 0)
        ProcessInfo.processInfo.performExpiringActivity(withReason: "Fermeture du coffre") { expired in
            // Le temps accordé est épuisé : rendre la main aussitôt.
            if expired { done.signal() } else { done.wait() }
        }
        return { done.signal() }
        #else
        return {}
        #endif
    }
}
