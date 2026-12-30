#include "api.h"
#include "../queue/api.h"

int dispatch(int depth) { return depth <= 0 ? 0 : enqueue(depth - 1); }
