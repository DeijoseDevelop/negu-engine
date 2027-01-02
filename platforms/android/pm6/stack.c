#define _GNU_SOURCE
#include "negu.h"
#include <assert.h>
#include <pthread.h>
#include <stdio.h>
#include <sys/mman.h>
#include <unistd.h>

enum { STACK_BYTES = 1024 * 1024 };

int contract_main(int argc, char **argv);

static void *run(void *arg) {
    pthread_attr_t attr;
    size_t size;
    assert(!pthread_getattr_np(pthread_self(), &attr));
    assert(!pthread_attr_getstacksize(&attr, &size));
    assert(!pthread_attr_destroy(&attr));
    printf("stack=%zu\n", size);
    if (gettid() != getpid()) assert(size <= STACK_BYTES);
    assert(!contract_main(2, arg));

    NeguEngineConfig config = negu_config_default();
    config.max_jobs = 1;
    NeguEngine *engine;
    NeguContext *ctx;
    NeguValue fn, receiver = negu_value_undefined();
    assert(negu_engine_new(&config, &engine) == NEGU_OK);
    assert(negu_context_new(engine, &ctx) == NEGU_OK);
    assert(negu_global_get(ctx, "Object", &fn) == NEGU_OK);
    assert(negu_enqueue_job(ctx, fn, receiver, NULL, 0) == NEGU_OK);
    assert(negu_enqueue_job(ctx, fn, receiver, NULL, 0) == NEGU_ERR_JOB_QUEUE_FULL);
    size_t count;
    assert(negu_poll_jobs(ctx, 2, &count) == NEGU_OK && count == 1);
    assert(negu_context_free(ctx) == NEGU_OK);
    negu_engine_free(engine);
    return NULL;
}

int main(int argc, char **argv) {
    assert(argc == 2);
    run(argv);
    pthread_t thread;
    pthread_attr_t attr;
    assert(!pthread_attr_init(&attr));
    // Bionic puede ampliar la reserva solicitada para alojar el TLS.
    long page = sysconf(_SC_PAGESIZE);
    assert(page > 0);
    char *base = mmap(NULL, STACK_BYTES + page, PROT_NONE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
    assert(base != MAP_FAILED);
    assert(!mprotect(base + page, STACK_BYTES, PROT_READ | PROT_WRITE));
    assert(!pthread_attr_setstack(&attr, base + page, STACK_BYTES));
    assert(!pthread_create(&thread, &attr, run, argv));
    assert(!pthread_attr_destroy(&attr));
    assert(!pthread_join(thread, NULL));
    assert(!munmap(base, STACK_BYTES + page));
    return 0;
}
