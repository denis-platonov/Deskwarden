/* A made-up webcam for check-camera.sh, loaded in front of the C library.
 *
 * /dev/videoN is an ordinary file there, which holds the one picture that
 * camera sees: a JPEG, or raw YUYV of 640 by 480. An empty one is a camera's
 * second file, which gives no pictures.
 *
 *   FAKE_BUSY=1    another app has the camera
 *   FAKE_GONE=<n>  it is unplugged after that many pictures
 */
#define _GNU_SOURCE
#include <dlfcn.h>
#include <errno.h>
#include <fcntl.h>
#include <linux/videodev2.h>
#include <poll.h>
#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/ioctl.h>
#include <sys/mman.h>
#include <sys/stat.h>
#include <unistd.h>

#define FILES 1024
static int camera[FILES], jpeg[FILES], waiting[FILES], taken;
static long size[FILES];

static int opened(int fd, const char *path) {
  if (fd >= 0 && fd < FILES && strncmp(path, "/dev/video", 10) == 0) {
    unsigned char start[2] = {0, 0};
    struct stat about;
    fstat(fd, &about);
    camera[fd] = 1;
    size[fd] = about.st_size;
    if (pread(fd, start, 2, 0) == 2) jpeg[fd] = start[0] == 0xff && start[1] == 0xd8;
  }
  return fd;
}

int open64(const char *path, int flags, ...) {
  static int (*real)(const char *, int, ...);
  if (!real) real = dlsym(RTLD_NEXT, "open64");
  va_list rest;
  va_start(rest, flags);
  int mode = va_arg(rest, int);
  va_end(rest);
  return opened(real(path, flags, mode), path);
}

int close(int fd) {
  static int (*real)(int);
  if (!real) real = dlsym(RTLD_NEXT, "close");
  if (fd >= 0 && fd < FILES) camera[fd] = 0;
  return real(fd);
}

int poll(struct pollfd *all, nfds_t count, int patience) {
  static int (*real)(struct pollfd *, nfds_t, int);
  if (!real) real = dlsym(RTLD_NEXT, "poll");
  if (count == 1 && all->fd >= 0 && all->fd < FILES && camera[all->fd]) {
    usleep(30000);
    all->revents = POLLIN;
    return 1;
  }
  return real(all, count, patience);
}

void *mmap(void *at, size_t length, int may, int how, int fd, off_t from) {
  static void *(*real)(void *, size_t, int, int, int, off_t);
  if (!real) real = dlsym(RTLD_NEXT, "mmap");
  if (fd < 0 || fd >= FILES || !camera[fd]) return real(at, length, may, how, fd, from);
  void *room = real(NULL, length, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
  if (pread(fd, room, length, 0) < 0) return MAP_FAILED;
  return room;
}

static int no(int why) {
  errno = why;
  return -1;
}

int ioctl(int fd, unsigned long what, ...) {
  static int (*real)(int, unsigned long, ...);
  if (!real) real = dlsym(RTLD_NEXT, "ioctl");
  va_list rest;
  va_start(rest, what);
  void *about = va_arg(rest, void *);
  va_end(rest);
  if (fd < 0 || fd >= FILES || !camera[fd]) return real(fd, what, about);
  switch ((unsigned)what) {
    case VIDIOC_QUERYCAP: {
      struct v4l2_capability *able = about;
      able->device_caps = V4L2_CAP_STREAMING | (size[fd] ? V4L2_CAP_VIDEO_CAPTURE : V4L2_CAP_META_CAPTURE);
      able->capabilities = V4L2_CAP_DEVICE_CAPS | V4L2_CAP_STREAMING | V4L2_CAP_VIDEO_CAPTURE;
      return 0;
    }
    case VIDIOC_S_FMT: {
      struct v4l2_pix_format *shape = &((struct v4l2_format *)about)->fmt.pix;
      if (getenv("FAKE_BUSY")) return no(EBUSY);
      shape->width = 640;
      shape->height = 480;
      shape->pixelformat = jpeg[fd] ? V4L2_PIX_FMT_MJPEG : V4L2_PIX_FMT_YUYV;
      shape->bytesperline = jpeg[fd] ? 0 : 1280;
      shape->sizeimage = size[fd];
      return 0;
    }
    case VIDIOC_REQBUFS:
      ((struct v4l2_requestbuffers *)about)->count = 2;
      return 0;
    case VIDIOC_QUERYBUF:
      ((struct v4l2_buffer *)about)->length = size[fd];
      return 0;
    case VIDIOC_QBUF:
      waiting[fd]++;
      return 0;
    case VIDIOC_DQBUF: {
      struct v4l2_buffer *buffer = about;
      const char *gone = getenv("FAKE_GONE");
      if (gone && taken >= atoi(gone)) return no(ENODEV);
      if (waiting[fd] <= 0) return no(EAGAIN);
      waiting[fd]--;
      buffer->index = taken++ % 2;
      buffer->bytesused = size[fd];
      return 0;
    }
    case VIDIOC_STREAMON:
      fprintf(stderr, "light on\n");
      return 0;
    case VIDIOC_STREAMOFF:
      fprintf(stderr, "light off\n");
      return 0;
  }
  return no(ENOTTY);
}
