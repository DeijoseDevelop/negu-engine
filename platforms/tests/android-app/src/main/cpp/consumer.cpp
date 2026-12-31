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
        negu::Context ctx(engine);
        auto program = ctx.install_module(image);
        double answer = ctx.invoke(program).as_number();
        ctx.uninstall(program);
        return answer == 42;
    } catch (...) {
        return JNI_FALSE;
    }
}
