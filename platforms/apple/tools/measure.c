#include "Apple.h"
#include <assert.h>
#include <stdio.h>
#include <string.h>
#include <time.h>
static double milliseconds(void) {
  return clock_gettime_nsec_np(CLOCK_UPTIME_RAW) * 1e-6;
}
static const char *sendFrame(Session *s, const char *b) {
  return apple_exchange(s, true, (const unsigned char *)b, strlen(b));
}
static void patches(int n) {
  Session *s = apple_new();
  char frame[64000];
  for (int j = 0; j < n; j++) {
    int off = sprintf(frame, "\033_B+app-window w { +view row-%d {\n", j);
    for (int i = 0; i < 100; i++)
      off += sprintf(frame + off, "+button item-%d label=Start\n", j * 100 + i);
    sprintf(frame + off, "} }\n\033\\");
    const char *reply = sendFrame(s, frame);
    assert(reply && strstr(reply, "item-"));
  }
  const char *result = NULL;
  for (int k = 0; k < 4; k++) {
    double start = milliseconds();
    for (int i = 0; i < 1000; i++) {
      sprintf(frame, "\033_B@button item-52 label=Go%d\n\033\\", i);
      result = sendFrame(s, frame);
      assert(result && strstr(result, "item-52") && strstr(result, "Go"));
    }
    printf("%d buttons: %.2f us/patch %lu bytes\n", n * 100,
           milliseconds() - start, strlen(result));
  }
  apple_free(s);
}
static void layout(void) {
  char styles[8192] = "[{\"class\":\"flex-row flex-wrap\"}";
  for (int i = 0; i < 100; i++)
    strcat(styles, ",{\"class\":\"w-10\"}");
  strcat(styles, "]");
  for (int fresh = 0; fresh < 2; fresh++) {
    FlexTree *tree = NULL;
    double start = milliseconds();
    for (int k = 0; k < 500; k++) {
      AppleBox boxes[101] = {{0, 0, 440, -1}};
      for (int j = 1; j <= 100; j++)
        boxes[j] = (AppleBox){0, 0, 40, 20};
      boxes[25].height += k % 2;
      if (!tree)
        tree = apple_flex_new(styles);
      bool ok = apple_layout(tree, boxes, 101);
      assert(ok);
      assert(boxes[0].height == 200 + k % 2);
      if (fresh) {
        apple_flex_free(tree);
        tree = NULL;
      }
    }
    apple_flex_free(tree);
    printf("%s 100-child layout %.2f us\n", fresh ? "fresh" : "retained",
           2 * (milliseconds() - start));
  }
}

int main(void) {
  for (int rows = 1; rows <= 100; rows *= 10)
    patches(rows);
  layout();
  return 0;
}
