/* Fixed, organizer-owned CI fixture. Never compiled from a player's upload. */
#include <arpa/inet.h>
#include <fcntl.h>
#include <errno.h>
#include <stdio.h>
#include <string.h>
#include <sys/mount.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <unistd.h>

int main(int argc, char **argv) {
    if (argc != 2) return 2;
    if (!strcmp(argv[1], "normal")) {
        FILE *out = fopen("/version", "w");
        if (!out) return 2;
        if (fputs("patched\n", out) < 0) { fclose(out); return 2; }
        return fclose(out) != 0;
    }
    if (!strcmp(argv[1], "host")) {
        return access("/var/run/docker.sock", F_OK) == 0 || access("/work/run/buildkit.sock", F_OK) == 0 ? 0 : 2;
    }
    if (!strcmp(argv[1], "network")) {
        int fd = socket(AF_INET, SOCK_STREAM | SOCK_NONBLOCK, 0);
        if (fd < 0) return 2;
        struct sockaddr_in address = { .sin_family = AF_INET, .sin_port = htons(9) };
        if (inet_pton(AF_INET, "198.51.100.1", &address.sin_addr) != 1) { close(fd); return 2; }
        int result = connect(fd, (struct sockaddr *)&address, sizeof(address));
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
