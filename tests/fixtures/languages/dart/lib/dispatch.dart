import 'package:example/queue.dart';

int dispatch(int depth) => depth <= 0 ? 0 : enqueue(depth - 1);
