#include <spawn.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/types.h>

extern char **environ;
extern pid_t responsibility_get_pid_responsible_for_pid(pid_t);
extern int responsibility_spawnattrs_setdisclaim(posix_spawnattr_t *attrs, int disclaim);

int main(int argc, char **argv) {
  if (argc > 2 && strcmp(argv[1], "exec") == 0) {
    posix_spawnattr_t attr;
    posix_spawnattr_init(&attr);
    posix_spawnattr_setflags(&attr, POSIX_SPAWN_SETEXEC);
    responsibility_spawnattrs_setdisclaim(&attr, 1);
    pid_t pid;
    int err = posix_spawn(&pid, argv[2], NULL, &attr, argv + 2, environ);
    fprintf(stderr, "spawn failed: %s\n", strerror(err));
    return 1;
  }
  for (int i = 1; i < argc; i++) {
    pid_t pid = atoi(argv[i]);
    printf("%d %d\n", pid, responsibility_get_pid_responsible_for_pid(pid));
  }
  return 0;
}
