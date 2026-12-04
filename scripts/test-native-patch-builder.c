/* Fixed, organizer-owned CI fixture. Never compiled from a player's upload. */
#include <arpa/inet.h>
#include <fcntl.h>
#include <errno.h>
#include <linux/keyctl.h>
#include <stdio.h>
#include <string.h>
#include <sys/mount.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/syscall.h>
#include <unistd.h>

int main(int argc, char **argv) {
    if (argc != 2) return 2;
    int scratch = !strcmp(argv[1], "scratch");
    int exhausted = !strcmp(argv[1], "scratch-exhausted");
    if (scratch || exhausted) {
        /* Real temporary compiler-like output, not sparse truncation. The
         * successful case removes it before export, so final image size cannot
         * predict this storage requirement. CI supplies 3 GiB of work storage. */
        FILE *temporary = fopen("/compiler-scratch", "w");
        if (!temporary) return 2;
        static const unsigned char block[1024 * 1024] = {0};
        int blocks = exhausted ? 4096 : 2048;
        for (int i = 0; i < blocks; i++) {
            if (fwrite(block, 1, sizeof(block), temporary) != sizeof(block)) {
                perror("fixed scratch fixture");
                fclose(temporary);
                return 2;
            }
        }
        if (fclose(temporary) != 0) { perror("fixed scratch fixture"); return 2; }
        if (unlink("/compiler-scratch") != 0 || exhausted) return 2;
    }
    if (!strcmp(argv[1], "normal") || scratch) {
        /* runc accepts an unavailable keyring API; uploads must never gain it. */
        if (syscall(SYS_keyctl, KEYCTL_JOIN_SESSION_KEYRING, NULL, 0, 0, 0) >= 0 ||
            (errno != ENOSYS && errno != EPERM)) return 2;
        FILE *out = fopen("/version", "w");
        if (!out) return 2;
        if (fputs("patched\n", out) < 0) { fclose(out); return 2; }
        return fclose(out) != 0;
    }
    if (!strcmp(argv[1], "host")) {
        return access("/var/run/docker.sock", F_OK) == 0 || access("/work/run/buildkit.sock", F_OK) == 0 ? 0 : 2;
    }
    if (!strcmp(argv[1], "network") || !strcmp(argv[1], "network-datagram") || !strcmp(argv[1], "network6-datagram")) {
        int family = !strcmp(argv[1], "network6-datagram") ? AF_INET6 : AF_INET;
        int kind = !strcmp(argv[1], "network") ? SOCK_STREAM : SOCK_DGRAM;
        int fd = socket(family, kind | SOCK_NONBLOCK, 0);
        if (fd < 0) return 2;
        struct sockaddr_in v4 = { .sin_family = AF_INET, .sin_port = htons(9) };
        struct sockaddr_in6 v6 = { .sin6_family = AF_INET6, .sin6_port = htons(9) };
        const char *ip = family == AF_INET ? "198.51.100.1" : "2001:db8::1";
        void *address = family == AF_INET ? (void *)&v4.sin_addr : (void *)&v6.sin6_addr;
        if (inet_pton(family, ip, address) != 1) { close(fd); return 2; }
        int result = family == AF_INET
            ? connect(fd, (struct sockaddr *)&v4, sizeof(v4))
            : connect(fd, (struct sockaddr *)&v6, sizeof(v6));
        int denied = result < 0 && (errno == ENETUNREACH || errno == EHOSTUNREACH || errno == EACCES || errno == EPERM);
        close(fd);
        return denied ? 2 : 0;
    }
    if (!strcmp(argv[1], "privileged")) {
        if (mkdir("/mount-test", 0700) != 0) return 2;
        return mount("none", "/mount-test", "tmpfs", 0, NULL) == 0 ? 0 : 2;
    }
    return 2;
}
