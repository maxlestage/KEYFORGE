import Foundation

// Un trousseau en mémoire, aussi strict que celui d'iOS sur ce qui compte ici : un élément est
// désigné par son service, son compte, son groupe et sa synchronisation, et un élément
// synchronisable ne peut pas être « cet appareil seulement ».

public typealias CFDictionary = [String: Any]
public typealias CFTypeRef = AnyObject
public typealias OSStatus = Int32

public let errSecSuccess: OSStatus = 0
public let errSecParam: OSStatus = -50
public let errSecDuplicateItem: OSStatus = -25299
public let errSecItemNotFound: OSStatus = -25300
public let errSecDecode: OSStatus = -26275
public let errSecMissingEntitlement: OSStatus = -34018

public let kCFBooleanTrue: Bool? = true
public let kCFBooleanFalse: Bool? = false

public let kSecClass = "class"
public let kSecClassGenericPassword = "genp"
public let kSecAttrService = "svce"
public let kSecAttrAccount = "acct"
public let kSecAttrAccessGroup = "agrp"
public let kSecAttrSynchronizable = "sync"
public let kSecAttrAccessible = "pdmn"
public let kSecAttrAccessibleWhenUnlocked = "ak"
public let kSecAttrAccessibleWhenUnlockedThisDeviceOnly = "aku"
public let kSecValueData = "v_Data"
public let kSecReturnData = "r_Data"
public let kSecReturnAttributes = "r_Attributes"
public let kSecMatchLimit = "m_Limit"
public let kSecMatchLimitOne = "m_LimitOne"
public let kSecMatchLimitAll = "m_LimitAll"

public func SecCopyErrorMessageString(_ status: OSStatus, _ reserved: UnsafeMutableRawPointer?) -> String? {
    "code \(status)"
}

private struct Row {
    var service: String, account: String, group: String
    var isSynchronizable: Bool, accessibility: String
    var data: Data
}

private let groups = ["EQUIPE.com.maxlestage.KeyForge.shared", "EQUIPE.com.maxlestage.KeyForge"]
private let lock = NSLock()
nonisolated(unsafe) private var rows: [Row] = []

private func flag(_ query: CFDictionary, _ name: String) -> Bool { query[name] as? Bool ?? false }

private func matches(_ row: Row, _ query: CFDictionary) -> Bool {
    func same(_ value: String, _ name: String) -> Bool { (query[name] as? String).map { $0 == value } ?? true }
    return row.isSynchronizable == flag(query, kSecAttrSynchronizable)
        && same(row.service, kSecAttrService) && same(row.account, kSecAttrAccount)
        && same(row.group, kSecAttrAccessGroup)
}

private func refusal(_ query: CFDictionary) -> OSStatus? {
    guard query[kSecClass] as? String == kSecClassGenericPassword else { return errSecParam }
    if let group = query[kSecAttrAccessGroup] as? String, !groups.contains(group) { return errSecMissingEntitlement }
    return nil
}

private func attributes(_ row: Row) -> [String: Any] {
    [kSecAttrService: row.service, kSecAttrAccount: row.account, kSecAttrAccessGroup: row.group]
}

@discardableResult
public func SecItemCopyMatching(_ query: CFDictionary, _ result: UnsafeMutablePointer<CFTypeRef?>?) -> OSStatus {
    lock.lock()
    defer { lock.unlock() }
    if let status = refusal(query) { return status }
    let found = rows.filter { matches($0, query) }
    guard let first = found.first else { return errSecItemNotFound }
    func answer(_ row: Row) -> Any {
        guard flag(query, kSecReturnAttributes) else { return row.data }
        var answer = attributes(row)
        if flag(query, kSecReturnData) { answer[kSecValueData] = row.data }
        return answer
    }
    if query[kSecMatchLimit] as? String == kSecMatchLimitAll {
        let all = found.map(answer)
        result?.pointee = (all as? [[String: Any]]).map { $0 as AnyObject } ?? all as AnyObject
    } else {
        result?.pointee = answer(first) as AnyObject
    }
    return errSecSuccess
}

@discardableResult
public func SecItemAdd(_ query: CFDictionary, _ result: UnsafeMutablePointer<CFTypeRef?>?) -> OSStatus {
    lock.lock()
    defer { lock.unlock() }
    if let status = refusal(query) { return status }
    guard query[kSecMatchLimit] == nil,
          let service = query[kSecAttrService] as? String, let account = query[kSecAttrAccount] as? String,
          let accessibility = query[kSecAttrAccessible] as? String, let data = query[kSecValueData] as? Data
    else { return errSecParam }
    let row = Row(
        service: service, account: account, group: query[kSecAttrAccessGroup] as? String ?? groups[0],
        isSynchronizable: flag(query, kSecAttrSynchronizable), accessibility: accessibility, data: data
    )
    if row.isSynchronizable, accessibility == kSecAttrAccessibleWhenUnlockedThisDeviceOnly { return errSecParam }
    let isKnown = rows.contains {
        $0.service == service && $0.account == account && $0.group == row.group
            && $0.isSynchronizable == row.isSynchronizable
    }
    if isKnown { return errSecDuplicateItem }
    rows.append(row)
    if flag(query, kSecReturnAttributes) { result?.pointee = attributes(row) as AnyObject }
    return errSecSuccess
}

@discardableResult
public func SecItemUpdate(_ query: CFDictionary, _ changes: CFDictionary) -> OSStatus {
    lock.lock()
    defer { lock.unlock() }
    if let status = refusal(query) { return status }
    let found = rows.indices.filter { matches(rows[$0], query) }
    guard !found.isEmpty else { return errSecItemNotFound }
    for index in found {
        if let data = changes[kSecValueData] as? Data { rows[index].data = data }
        if let accessibility = changes[kSecAttrAccessible] as? String { rows[index].accessibility = accessibility }
    }
    return errSecSuccess
}

@discardableResult
public func SecItemDelete(_ query: CFDictionary) -> OSStatus {
    lock.lock()
    defer { lock.unlock() }
    if let status = refusal(query) { return status }
    let before = rows.count
    rows.removeAll { matches($0, query) }
    return rows.count < before ? errSecSuccess : errSecItemNotFound
}
