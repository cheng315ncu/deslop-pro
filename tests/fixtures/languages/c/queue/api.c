#include "api.h"
#include "../dispatch/api.h"

int enqueue(int depth) { return depth <= 0 ? 0 : dispatch(depth - 1); }
