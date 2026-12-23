#include <stdio.h>
#include "geo.h"
int main(void){ printf("%lld\n",(long long)geo_area(3,4)); geo_at(7); printf("%s\n",geo_error()); char*s=geo_greet("c"); printf("%s\n",s); geo_free(s); return geo_error()!=0; }
