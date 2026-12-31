import CNegu
import Foundation

public struct NeguError: Error {
    public let status: UInt32
}

private func check(_ status: NeguStatus) throws {
    if status != NEGU_OK { throw NeguError(status: UInt32(status.rawValue)) }
}

/// Ejecuta un script síncrono con resultado numérico en un contexto aislado.
public func runNumber(_ image: Data) throws -> Double {
    var config = negu_config_default()
    var engine: OpaquePointer?
    try check(negu_engine_new(&config, &engine))
    defer { negu_engine_free(engine) }

    var module: OpaquePointer?
    try image.withUnsafeBytes { (bytes: UnsafeRawBufferPointer) in
        try check(negu_module_load_nbc(engine, bytes.bindMemory(to: UInt8.self).baseAddress,
                                     bytes.count, &module))
    }
    defer { negu_module_free(module) }

    var context: OpaquePointer?
    try check(negu_context_new(engine, &context))
    defer { _ = negu_context_free(context) }
    var value = negu_value_undefined()
    try check(negu_run_module(context, module, &value))
    var number = 0.0
    try check(negu_value_as_number(value, &number))
    return number
}
