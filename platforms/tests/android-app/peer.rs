// Sonda del host ajena al motor. JNI exige este nombre único y la firma de peer().
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_negu_consumer_NativeConsumers_peer(
    _env: *mut core::ffi::c_void,
    _owner: *mut core::ffi::c_void,
) -> i32 {
    42
}
