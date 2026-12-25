/* rss-run — lanzador mínimo de bajo RSS para negu-lab.
 *
 * En Linux, fork()/vfork()/posix_spawn() heredan mm->hiwater_rss del padre
 * en el execve() inicial, por lo que wait4() desde el proceso de negu-lab
 * devuelve max(RSS_padre, RSS_hijo). Ejecutar desde este lanzador mínimo
 * mantiene el piso de medición por debajo del RSS de los motores ligeros y
 * publica parent_maxrss_kib para detectar explícitamente cualquier máscara.
 *
 * Uso: rss-run <archivo-estadisticas> <programa> [args...]
 */
#define _POSIX_C_SOURCE 200809L
#define _DEFAULT_SOURCE
#ifdef __APPLE__
#define _DARWIN_C_SOURCE
#endif
#include <errno.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/resource.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>

static unsigned long long diff_ns(struct timespec a, struct timespec b) {
    long long sec = (long long)b.tv_sec - (long long)a.tv_sec;
    long long nsec = (long long)b.tv_nsec - (long long)a.tv_nsec;
    if (nsec < 0) {
        sec -= 1;
        nsec += 1000000000LL;
    }
    if (sec < 0) {
        return 0;
    }
    return (unsigned long long)sec * 1000000000ULL + (unsigned long long)nsec;
}

static long rusage_maxrss_kib(const struct rusage *ru) {
#ifdef __APPLE__
    return ru->ru_maxrss / 1024;
#else
    return ru->ru_maxrss;
#endif
}

static long current_self_rss_kib(void) {
#ifdef __linux__
    /* En Linux, fork() copia get_mm_rss(oldmm) (VmRSS actual), no
     * signal->maxrss heredado del proceso que invocó a rss-run. */
    FILE *f = fopen("/proc/self/status", "r");
    if (f) {
        char line[128];
        while (fgets(line, sizeof(line), f)) {
            long kib = 0;
            if (sscanf(line, "VmRSS: %ld kB", &kib) == 1) {
                fclose(f);
                return kib;
            }
        }
        fclose(f);
    }
#endif
    struct rusage self_ru;
    memset(&self_ru, 0, sizeof(self_ru));
    if (getrusage(RUSAGE_SELF, &self_ru) != 0) {
        return -1;
    }
    return rusage_maxrss_kib(&self_ru);
}

int main(int argc, char **argv) {
    if (argc < 3) {
        fprintf(stderr, "uso: rss-run <archivo-estadisticas> <programa> [args...]\n");
        return 2;
    }
    const char *stat_path = argv[1];

    long parent_rss_kib = current_self_rss_kib();
    if (parent_rss_kib < 0) {
        perror("current_self_rss_kib");
        return 2;
    }

    struct timespec t0, t1;
    if (clock_gettime(CLOCK_MONOTONIC, &t0) != 0) {
        perror("clock_gettime");
        return 2;
    }

    pid_t pid = fork();
    if (pid < 0) {
        perror("fork");
        return 2;
    }
    if (pid == 0) {
        execvp(argv[2], &argv[2]);
        perror("execvp");
        _exit(127);
    }

    int status = 0;
    struct rusage child_ru;
    memset(&child_ru, 0, sizeof(child_ru));
    pid_t rc;
    do {
        rc = wait4(pid, &status, 0, &child_ru);
    } while (rc < 0 && errno == EINTR);
    if (rc < 0) {
        perror("wait4");
        return 2;
    }

    if (clock_gettime(CLOCK_MONOTONIC, &t1) != 0) {
        perror("clock_gettime");
        return 2;
    }

    int exit_code = -1;
    int term_sig = 0;
    if (WIFEXITED(status)) {
        exit_code = WEXITSTATUS(status);
    } else if (WIFSIGNALED(status)) {
        term_sig = WTERMSIG(status);
    }

    FILE *f = fopen(stat_path, "w");
    if (!f) {
        perror("fopen");
        return 2;
    }
    fprintf(f, "wall_ns=%llu\nmaxrss_kib=%ld\nparent_maxrss_kib=%ld\nexit_code=%d\nterm_sig=%d\n",
            diff_ns(t0, t1),
            rusage_maxrss_kib(&child_ru),
            parent_rss_kib,
            exit_code,
            term_sig);
    if (fclose(f) != 0) {
        perror("fclose");
        return 2;
    }
    return 0;
}
