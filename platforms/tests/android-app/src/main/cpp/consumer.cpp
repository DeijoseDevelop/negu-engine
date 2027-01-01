#include <jni.h>
#include <negu.hpp>

extern "C" int check_c_clients(NeguEngine *, NeguModule *, int);

extern "C" JNIEXPORT jboolean JNICALL
Java_dev_negu_consumer_NativeConsumers_run(JNIEnv *env, jobject, jbyteArray bytes, jboolean compiler) {
    try {
        auto length = env->GetArrayLength(bytes);
        std::vector<uint8_t> data(length);
        env->GetByteArrayRegion(bytes, 0, length, reinterpret_cast<jbyte *>(data.data()));
        if (env->ExceptionCheck()) return JNI_FALSE;
        negu::Engine engine;
        auto image = engine.load_nbc(data);
        if (!check_c_clients(engine.raw(), image.raw(), compiler)) return JNI_FALSE;
        if (!negu::Engine::supports_abi_1_3()) return JNI_FALSE;
        negu::Context ctx(engine);
        auto program = ctx.install_module(image);
        double answer = ctx.invoke(program).as_number();
        ctx.uninstall(program);
        if (answer != 42) return JNI_FALSE;
        negu::Object object = negu::Object::create(ctx);
        auto array = negu::Array::create(ctx, 0);
        if (array.push(negu::Value::int32(20)) != 1) return JNI_FALSE;
        object.set("v", array.get(0));
        if (object.get("v").as_number() != 20.0) return JNI_FALSE;
        auto buffer = negu::ArrayBuffer::create(ctx, 8);
        const std::vector<uint8_t> bytes = {1, 2, 3, 4};
        buffer.write(2, bytes);
        if (buffer.read(2, 4) != bytes) return JNI_FALSE;
        auto fn = negu::HostFunction::create(
            ctx, "answer", 0, [](negu::Context &, negu::Value, const std::vector<negu::Value> &) {
                return negu::Value::int32(42);
            });
        if (fn.call().as_number() != 42.0) return JNI_FALSE;
        return true;
    } catch (...) {
        return JNI_FALSE;
    }
}
