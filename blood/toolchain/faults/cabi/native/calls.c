#include <stdint.h>
#include <string.h>
static uint64_t mix(uint64_t h, uint64_t v){ return (h ^ v) * 1099511628211ull; }
static uint64_t f4(float x){ uint32_t u; memcpy(&u,&x,4); return u; }
static uint64_t f8(double x){ uint64_t u; memcpy(&u,&x,8); return u; }
typedef struct { uint8_t m0; } S1;
static uint64_t h_S1(uint64_t h, S1 s){ h=mix(h,(uint64_t)s.m0); return h; }
typedef struct { uint8_t m0; int8_t m1; } S2;
static uint64_t h_S2(uint64_t h, S2 s){ h=mix(h,(uint64_t)s.m0); h=mix(h,(uint64_t)(int64_t)s.m1); return h; }
typedef struct { uint8_t m0; uint8_t m1; uint8_t m2; } S3;
static uint64_t h_S3(uint64_t h, S3 s){ h=mix(h,(uint64_t)s.m0); h=mix(h,(uint64_t)s.m1); h=mix(h,(uint64_t)s.m2); return h; }
typedef struct { uint16_t m0; int16_t m1; } S4;
static uint64_t h_S4(uint64_t h, S4 s){ h=mix(h,(uint64_t)s.m0); h=mix(h,(uint64_t)(int64_t)s.m1); return h; }
typedef struct { uint8_t m0; uint8_t m1; uint8_t m2; uint8_t m3; uint8_t m4; } S5;
static uint64_t h_S5(uint64_t h, S5 s){ h=mix(h,(uint64_t)s.m0); h=mix(h,(uint64_t)s.m1); h=mix(h,(uint64_t)s.m2); h=mix(h,(uint64_t)s.m3); h=mix(h,(uint64_t)s.m4); return h; }
typedef struct { uint16_t m0; uint16_t m1; uint16_t m2; } S6;
static uint64_t h_S6(uint64_t h, S6 s){ h=mix(h,(uint64_t)s.m0); h=mix(h,(uint64_t)s.m1); h=mix(h,(uint64_t)s.m2); return h; }
typedef struct { int32_t m0; float m1; } S8;
static uint64_t h_S8(uint64_t h, S8 s){ h=mix(h,(uint64_t)(int64_t)s.m0); h=mix(h,f4(s.m1)); return h; }
typedef struct { float m0; float m1; } S8f;
static uint64_t h_S8f(uint64_t h, S8f s){ h=mix(h,f4(s.m0)); h=mix(h,f4(s.m1)); return h; }
typedef struct { double m0; } S8d;
static uint64_t h_S8d(uint64_t h, S8d s){ h=mix(h,f8(s.m0)); return h; }
typedef struct { int32_t m0; int32_t m1; float m2; } S12;
static uint64_t h_S12(uint64_t h, S12 s){ h=mix(h,(uint64_t)(int64_t)s.m0); h=mix(h,(uint64_t)(int64_t)s.m1); h=mix(h,f4(s.m2)); return h; }
typedef struct { int64_t m0; double m1; } S16;
static uint64_t h_S16(uint64_t h, S16 s){ h=mix(h,(uint64_t)(int64_t)s.m0); h=mix(h,f8(s.m1)); return h; }
typedef struct { float m0; float m1; float m2; float m3; } S16f;
static uint64_t h_S16f(uint64_t h, S16f s){ h=mix(h,f4(s.m0)); h=mix(h,f4(s.m1)); h=mix(h,f4(s.m2)); h=mix(h,f4(s.m3)); return h; }
typedef struct { int64_t m0; double m1; int32_t m2; uint32_t m3; } S24;
static uint64_t h_S24(uint64_t h, S24 s){ h=mix(h,(uint64_t)(int64_t)s.m0); h=mix(h,f8(s.m1)); h=mix(h,(uint64_t)(int64_t)s.m2); h=mix(h,(uint64_t)s.m3); return h; }
typedef struct { uint32_t m0; uint8_t m1; uint8_t m2; uint8_t m3; } S7;
static uint64_t h_S7(uint64_t h, S7 s){ h=mix(h,(uint64_t)s.m0); h=mix(h,(uint64_t)s.m1); h=mix(h,(uint64_t)s.m2); h=mix(h,(uint64_t)s.m3); return h; }
typedef struct { uint8_t m0; uint64_t m1; uint64_t m2; uint16_t m3; float m4; float m5; float m6; } S40;
static uint64_t h_S40(uint64_t h, S40 s){ h=mix(h,(uint64_t)s.m0); h=mix(h,(uint64_t)s.m1); h=mix(h,(uint64_t)s.m2); h=mix(h,(uint64_t)s.m3); h=mix(h,f4(s.m4)); h=mix(h,f4(s.m5)); h=mix(h,f4(s.m6)); return h; }
int16_t c_0(S8f a0, S8 a1, uint32_t a2, S1 a3) { uint64_t h=7; h=h_S8f(h,a0); h=h_S8(h,a1); h=mix(h,(uint64_t)a2); h=h_S1(h,a3); return (int16_t)h; }
S40 c_1(float a0, S8 a1, int64_t a2, uint64_t a3, S16f a4, S5 a5, S8 a6, S8 a7) { uint64_t h=7; h=mix(h,f4(a0)); h=h_S8(h,a1); h=mix(h,(uint64_t)(int64_t)a2); h=mix(h,(uint64_t)a3); h=h_S16f(h,a4); h=h_S5(h,a5); h=h_S8(h,a6); h=h_S8(h,a7); S40 o; memset(&o,0,sizeof o); o.m0=(uint8_t)(h>>0); o.m1=(uint64_t)(h>>1); o.m2=(uint64_t)(h>>2); o.m3=(uint16_t)(h>>3); o.m4=(float)(int32_t)(h>>4); o.m5=(float)(int32_t)(h>>5); o.m6=(float)(int32_t)(h>>6); return o; }
int8_t c_2(S8d a0, S24 a1, S2 a2, S16f a3, S40 a4, S3 a5, S2 a6, S24 a7) { uint64_t h=7; h=h_S8d(h,a0); h=h_S24(h,a1); h=h_S2(h,a2); h=h_S16f(h,a3); h=h_S40(h,a4); h=h_S3(h,a5); h=h_S2(h,a6); h=h_S24(h,a7); return (int8_t)h; }
S5 c_3(S16 a0, uint8_t a1, float a2, S8d a3, S16 a4, S16f a5) { uint64_t h=7; h=h_S16(h,a0); h=mix(h,(uint64_t)a1); h=mix(h,f4(a2)); h=h_S8d(h,a3); h=h_S16(h,a4); h=h_S16f(h,a5); S5 o; memset(&o,0,sizeof o); o.m0=(uint8_t)(h>>0); o.m1=(uint8_t)(h>>1); o.m2=(uint8_t)(h>>2); o.m3=(uint8_t)(h>>3); o.m4=(uint8_t)(h>>4); return o; }
S40 c_4(S5 a0, S12 a1) { uint64_t h=7; h=h_S5(h,a0); h=h_S12(h,a1); S40 o; memset(&o,0,sizeof o); o.m0=(uint8_t)(h>>0); o.m1=(uint64_t)(h>>1); o.m2=(uint64_t)(h>>2); o.m3=(uint16_t)(h>>3); o.m4=(float)(int32_t)(h>>4); o.m5=(float)(int32_t)(h>>5); o.m6=(float)(int32_t)(h>>6); return o; }
int16_t c_5(S3 a0, S7 a1, S3 a2, int16_t a3, int8_t a4) { uint64_t h=7; h=h_S3(h,a0); h=h_S7(h,a1); h=h_S3(h,a2); h=mix(h,(uint64_t)(int64_t)a3); h=mix(h,(uint64_t)(int64_t)a4); return (int16_t)h; }
S6 c_6(int64_t a0, int8_t a1, double a2, uint8_t a3, uint16_t a4, int16_t a5, S8d a6, S8 a7, int8_t a8) { uint64_t h=7; h=mix(h,(uint64_t)(int64_t)a0); h=mix(h,(uint64_t)(int64_t)a1); h=mix(h,f8(a2)); h=mix(h,(uint64_t)a3); h=mix(h,(uint64_t)a4); h=mix(h,(uint64_t)(int64_t)a5); h=h_S8d(h,a6); h=h_S8(h,a7); h=mix(h,(uint64_t)(int64_t)a8); S6 o; memset(&o,0,sizeof o); o.m0=(uint16_t)(h>>0); o.m1=(uint16_t)(h>>1); o.m2=(uint16_t)(h>>2); return o; }
float c_7(S2 a0, S2 a1, S4 a2) { uint64_t h=7; h=h_S2(h,a0); h=h_S2(h,a1); h=h_S4(h,a2); return (float)(int32_t)h; }
float c_8(S8d a0, S40 a1) { uint64_t h=7; h=h_S8d(h,a0); h=h_S40(h,a1); return (float)(int32_t)h; }
S16f c_9(double a0, S8 a1, _Bool a2, uint8_t a3, S40 a4, S3 a5, S8f a6, _Bool a7, uint8_t a8) { uint64_t h=7; h=mix(h,f8(a0)); h=h_S8(h,a1); h=mix(h,(uint64_t)a2); h=mix(h,(uint64_t)a3); h=h_S40(h,a4); h=h_S3(h,a5); h=h_S8f(h,a6); h=mix(h,(uint64_t)a7); h=mix(h,(uint64_t)a8); S16f o; memset(&o,0,sizeof o); o.m0=(float)(int32_t)(h>>0); o.m1=(float)(int32_t)(h>>1); o.m2=(float)(int32_t)(h>>2); o.m3=(float)(int32_t)(h>>3); return o; }
S12 c_10(float a0, S12 a1, S4 a2, double a3, S8f a4, S8d a5) { uint64_t h=7; h=mix(h,f4(a0)); h=h_S12(h,a1); h=h_S4(h,a2); h=mix(h,f8(a3)); h=h_S8f(h,a4); h=h_S8d(h,a5); S12 o; memset(&o,0,sizeof o); o.m0=(int32_t)(h>>0); o.m1=(int32_t)(h>>1); o.m2=(float)(int32_t)(h>>2); return o; }
int8_t c_11(S7 a0, uint8_t a1) { uint64_t h=7; h=h_S7(h,a0); h=mix(h,(uint64_t)a1); return (int8_t)h; }
S12 c_12(S12 a0, S40 a1, float a2, int64_t a3) { uint64_t h=7; h=h_S12(h,a0); h=h_S40(h,a1); h=mix(h,f4(a2)); h=mix(h,(uint64_t)(int64_t)a3); S12 o; memset(&o,0,sizeof o); o.m0=(int32_t)(h>>0); o.m1=(int32_t)(h>>1); o.m2=(float)(int32_t)(h>>2); return o; }
int8_t c_13(uint64_t a0, S8f a1, S4 a2, float a3, int64_t a4, S40 a5, int16_t a6, int8_t a7, S6 a8, uint64_t a9, _Bool a10) { uint64_t h=7; h=mix(h,(uint64_t)a0); h=h_S8f(h,a1); h=h_S4(h,a2); h=mix(h,f4(a3)); h=mix(h,(uint64_t)(int64_t)a4); h=h_S40(h,a5); h=mix(h,(uint64_t)(int64_t)a6); h=mix(h,(uint64_t)(int64_t)a7); h=h_S6(h,a8); h=mix(h,(uint64_t)a9); h=mix(h,(uint64_t)a10); return (int8_t)h; }
int16_t c_14(uint64_t a0, uint8_t a1, S5 a2) { uint64_t h=7; h=mix(h,(uint64_t)a0); h=mix(h,(uint64_t)a1); h=h_S5(h,a2); return (int16_t)h; }
_Bool c_15(int8_t a0, S24 a1, S4 a2, S7 a3) { uint64_t h=7; h=mix(h,(uint64_t)(int64_t)a0); h=h_S24(h,a1); h=h_S4(h,a2); h=h_S7(h,a3); return (h>>5)&1; }
int32_t c_16(int16_t a0, S40 a1, int64_t a2, int8_t a3, int8_t a4) { uint64_t h=7; h=mix(h,(uint64_t)(int64_t)a0); h=h_S40(h,a1); h=mix(h,(uint64_t)(int64_t)a2); h=mix(h,(uint64_t)(int64_t)a3); h=mix(h,(uint64_t)(int64_t)a4); return (int32_t)h; }
S3 c_17(double a0, int64_t a1, S16 a2, uint8_t a3, S6 a4, S8 a5, S3 a6, int8_t a7, S8d a8) { uint64_t h=7; h=mix(h,f8(a0)); h=mix(h,(uint64_t)(int64_t)a1); h=h_S16(h,a2); h=mix(h,(uint64_t)a3); h=h_S6(h,a4); h=h_S8(h,a5); h=h_S3(h,a6); h=mix(h,(uint64_t)(int64_t)a7); h=h_S8d(h,a8); S3 o; memset(&o,0,sizeof o); o.m0=(uint8_t)(h>>0); o.m1=(uint8_t)(h>>1); o.m2=(uint8_t)(h>>2); return o; }
S4 c_18(int64_t a0, S40 a1, float a2) { uint64_t h=7; h=mix(h,(uint64_t)(int64_t)a0); h=h_S40(h,a1); h=mix(h,f4(a2)); S4 o; memset(&o,0,sizeof o); o.m0=(uint16_t)(h>>0); o.m1=(int16_t)(h>>1); return o; }
S4 c_19(S6 a0, S6 a1, S3 a2, int8_t a3, S5 a4, _Bool a5, S7 a6, uint8_t a7, int8_t a8, S7 a9) { uint64_t h=7; h=h_S6(h,a0); h=h_S6(h,a1); h=h_S3(h,a2); h=mix(h,(uint64_t)(int64_t)a3); h=h_S5(h,a4); h=mix(h,(uint64_t)a5); h=h_S7(h,a6); h=mix(h,(uint64_t)a7); h=mix(h,(uint64_t)(int64_t)a8); h=h_S7(h,a9); S4 o; memset(&o,0,sizeof o); o.m0=(uint16_t)(h>>0); o.m1=(int16_t)(h>>1); return o; }
S16f c_20(S3 a0, int16_t a1, uint32_t a2, S8 a3, uint8_t a4, S16f a5) { uint64_t h=7; h=h_S3(h,a0); h=mix(h,(uint64_t)(int64_t)a1); h=mix(h,(uint64_t)a2); h=h_S8(h,a3); h=mix(h,(uint64_t)a4); h=h_S16f(h,a5); S16f o; memset(&o,0,sizeof o); o.m0=(float)(int32_t)(h>>0); o.m1=(float)(int32_t)(h>>1); o.m2=(float)(int32_t)(h>>2); o.m3=(float)(int32_t)(h>>3); return o; }
uint8_t c_21(S1 a0) { uint64_t h=7; h=h_S1(h,a0); return (uint8_t)h; }
S6 c_22(S3 a0, S16f a1, S3 a2, S4 a3, uint8_t a4, int64_t a5) { uint64_t h=7; h=h_S3(h,a0); h=h_S16f(h,a1); h=h_S3(h,a2); h=h_S4(h,a3); h=mix(h,(uint64_t)a4); h=mix(h,(uint64_t)(int64_t)a5); S6 o; memset(&o,0,sizeof o); o.m0=(uint16_t)(h>>0); o.m1=(uint16_t)(h>>1); o.m2=(uint16_t)(h>>2); return o; }
S16f c_23(S40 a0, float a1, int16_t a2, S4 a3, S16f a4, int16_t a5, S24 a6, S16 a7, S6 a8) { uint64_t h=7; h=h_S40(h,a0); h=mix(h,f4(a1)); h=mix(h,(uint64_t)(int64_t)a2); h=h_S4(h,a3); h=h_S16f(h,a4); h=mix(h,(uint64_t)(int64_t)a5); h=h_S24(h,a6); h=h_S16(h,a7); h=h_S6(h,a8); S16f o; memset(&o,0,sizeof o); o.m0=(float)(int32_t)(h>>0); o.m1=(float)(int32_t)(h>>1); o.m2=(float)(int32_t)(h>>2); o.m3=(float)(int32_t)(h>>3); return o; }
float c_24(S5 a0, S16f a1, double a2, S8f a3, double a4, S40 a5, uint16_t a6, int8_t a7, S7 a8, S8f a9, S6 a10) { uint64_t h=7; h=h_S5(h,a0); h=h_S16f(h,a1); h=mix(h,f8(a2)); h=h_S8f(h,a3); h=mix(h,f8(a4)); h=h_S40(h,a5); h=mix(h,(uint64_t)a6); h=mix(h,(uint64_t)(int64_t)a7); h=h_S7(h,a8); h=h_S8f(h,a9); h=h_S6(h,a10); return (float)(int32_t)h; }
_Bool c_25(S24 a0, int32_t a1, S3 a2, S16f a3, S8f a4, S7 a5, S8f a6) { uint64_t h=7; h=h_S24(h,a0); h=mix(h,(uint64_t)(int64_t)a1); h=h_S3(h,a2); h=h_S16f(h,a3); h=h_S8f(h,a4); h=h_S7(h,a5); h=h_S8f(h,a6); return (h>>5)&1; }
S8 c_26(uint32_t a0, S8f a1, S6 a2, _Bool a3) { uint64_t h=7; h=mix(h,(uint64_t)a0); h=h_S8f(h,a1); h=h_S6(h,a2); h=mix(h,(uint64_t)a3); S8 o; memset(&o,0,sizeof o); o.m0=(int32_t)(h>>0); o.m1=(float)(int32_t)(h>>1); return o; }
S6 c_27(S8f a0, S8f a1, float a2, uint64_t a3, double a4, uint8_t a5, float a6, S5 a7, S40 a8, S2 a9) { uint64_t h=7; h=h_S8f(h,a0); h=h_S8f(h,a1); h=mix(h,f4(a2)); h=mix(h,(uint64_t)a3); h=mix(h,f8(a4)); h=mix(h,(uint64_t)a5); h=mix(h,f4(a6)); h=h_S5(h,a7); h=h_S40(h,a8); h=h_S2(h,a9); S6 o; memset(&o,0,sizeof o); o.m0=(uint16_t)(h>>0); o.m1=(uint16_t)(h>>1); o.m2=(uint16_t)(h>>2); return o; }
S8 c_28(S4 a0) { uint64_t h=7; h=h_S4(h,a0); S8 o; memset(&o,0,sizeof o); o.m0=(int32_t)(h>>0); o.m1=(float)(int32_t)(h>>1); return o; }
S5 c_29(S16f a0, S7 a1, S16 a2, uint16_t a3, uint64_t a4, float a5, int64_t a6, uint64_t a7, S7 a8, float a9, uint32_t a10) { uint64_t h=7; h=h_S16f(h,a0); h=h_S7(h,a1); h=h_S16(h,a2); h=mix(h,(uint64_t)a3); h=mix(h,(uint64_t)a4); h=mix(h,f4(a5)); h=mix(h,(uint64_t)(int64_t)a6); h=mix(h,(uint64_t)a7); h=h_S7(h,a8); h=mix(h,f4(a9)); h=mix(h,(uint64_t)a10); S5 o; memset(&o,0,sizeof o); o.m0=(uint8_t)(h>>0); o.m1=(uint8_t)(h>>1); o.m2=(uint8_t)(h>>2); o.m3=(uint8_t)(h>>3); o.m4=(uint8_t)(h>>4); return o; }
int8_t c_30(S3 a0, S2 a1, S5 a2, uint16_t a3, uint64_t a4, S12 a5) { uint64_t h=7; h=h_S3(h,a0); h=h_S2(h,a1); h=h_S5(h,a2); h=mix(h,(uint64_t)a3); h=mix(h,(uint64_t)a4); h=h_S12(h,a5); return (int8_t)h; }
S16 c_31(int16_t a0, S6 a1, S16f a2, S1 a3, S16 a4) { uint64_t h=7; h=mix(h,(uint64_t)(int64_t)a0); h=h_S6(h,a1); h=h_S16f(h,a2); h=h_S1(h,a3); h=h_S16(h,a4); S16 o; memset(&o,0,sizeof o); o.m0=(int64_t)(h>>0); o.m1=(double)(int32_t)(h>>1); return o; }
uint8_t c_32(S1 a0, int8_t a1, S16f a2, double a3, S16 a4, S24 a5, S8f a6, S24 a7, int32_t a8) { uint64_t h=7; h=h_S1(h,a0); h=mix(h,(uint64_t)(int64_t)a1); h=h_S16f(h,a2); h=mix(h,f8(a3)); h=h_S16(h,a4); h=h_S24(h,a5); h=h_S8f(h,a6); h=h_S24(h,a7); h=mix(h,(uint64_t)(int64_t)a8); return (uint8_t)h; }
int32_t c_33(S16f a0, uint16_t a1, int16_t a2) { uint64_t h=7; h=h_S16f(h,a0); h=mix(h,(uint64_t)a1); h=mix(h,(uint64_t)(int64_t)a2); return (int32_t)h; }
S1 c_34(int16_t a0, float a1, float a2, S2 a3, int8_t a4, uint32_t a5) { uint64_t h=7; h=mix(h,(uint64_t)(int64_t)a0); h=mix(h,f4(a1)); h=mix(h,f4(a2)); h=h_S2(h,a3); h=mix(h,(uint64_t)(int64_t)a4); h=mix(h,(uint64_t)a5); S1 o; memset(&o,0,sizeof o); o.m0=(uint8_t)(h>>0); return o; }
S2 c_35(_Bool a0, S2 a1, S4 a2, S8 a3, S40 a4, S7 a5) { uint64_t h=7; h=mix(h,(uint64_t)a0); h=h_S2(h,a1); h=h_S4(h,a2); h=h_S8(h,a3); h=h_S40(h,a4); h=h_S7(h,a5); S2 o; memset(&o,0,sizeof o); o.m0=(uint8_t)(h>>0); o.m1=(int8_t)(h>>1); return o; }
S6 c_36(S24 a0, uint32_t a1, S8f a2, S8d a3, uint32_t a4, S2 a5, S40 a6) { uint64_t h=7; h=h_S24(h,a0); h=mix(h,(uint64_t)a1); h=h_S8f(h,a2); h=h_S8d(h,a3); h=mix(h,(uint64_t)a4); h=h_S2(h,a5); h=h_S40(h,a6); S6 o; memset(&o,0,sizeof o); o.m0=(uint16_t)(h>>0); o.m1=(uint16_t)(h>>1); o.m2=(uint16_t)(h>>2); return o; }
S8d c_37(S12 a0, S5 a1, S6 a2, S16 a3, S16f a4) { uint64_t h=7; h=h_S12(h,a0); h=h_S5(h,a1); h=h_S6(h,a2); h=h_S16(h,a3); h=h_S16f(h,a4); S8d o; memset(&o,0,sizeof o); o.m0=(double)(int32_t)(h>>0); return o; }
S1 c_38(uint64_t a0, S40 a1, S6 a2, uint64_t a3) { uint64_t h=7; h=mix(h,(uint64_t)a0); h=h_S40(h,a1); h=h_S6(h,a2); h=mix(h,(uint64_t)a3); S1 o; memset(&o,0,sizeof o); o.m0=(uint8_t)(h>>0); return o; }
S16 c_39(uint8_t a0) { uint64_t h=7; h=mix(h,(uint64_t)a0); S16 o; memset(&o,0,sizeof o); o.m0=(int64_t)(h>>0); o.m1=(double)(int32_t)(h>>1); return o; }
uint64_t c_40(S6 a0, uint16_t a1, S5 a2, S8 a3) { uint64_t h=7; h=h_S6(h,a0); h=mix(h,(uint64_t)a1); h=h_S5(h,a2); h=h_S8(h,a3); return h; }
S2 c_41(S16f a0) { uint64_t h=7; h=h_S16f(h,a0); S2 o; memset(&o,0,sizeof o); o.m0=(uint8_t)(h>>0); o.m1=(int8_t)(h>>1); return o; }
S1 c_42(S16f a0, S7 a1, int64_t a2, S5 a3, _Bool a4, int16_t a5, S40 a6) { uint64_t h=7; h=h_S16f(h,a0); h=h_S7(h,a1); h=mix(h,(uint64_t)(int64_t)a2); h=h_S5(h,a3); h=mix(h,(uint64_t)a4); h=mix(h,(uint64_t)(int64_t)a5); h=h_S40(h,a6); S1 o; memset(&o,0,sizeof o); o.m0=(uint8_t)(h>>0); return o; }
int16_t c_43(S1 a0, S1 a1, S4 a2, S6 a3, S1 a4) { uint64_t h=7; h=h_S1(h,a0); h=h_S1(h,a1); h=h_S4(h,a2); h=h_S6(h,a3); h=h_S1(h,a4); return (int16_t)h; }
uint64_t c_44(uint32_t a0, S4 a1, S8 a2, uint64_t a3, int32_t a4, uint64_t a5) { uint64_t h=7; h=mix(h,(uint64_t)a0); h=h_S4(h,a1); h=h_S8(h,a2); h=mix(h,(uint64_t)a3); h=mix(h,(uint64_t)(int64_t)a4); h=mix(h,(uint64_t)a5); return h; }
S1 c_45(S4 a0, S5 a1, int32_t a2) { uint64_t h=7; h=h_S4(h,a0); h=h_S5(h,a1); h=mix(h,(uint64_t)(int64_t)a2); S1 o; memset(&o,0,sizeof o); o.m0=(uint8_t)(h>>0); return o; }
S16f c_46(int64_t a0) { uint64_t h=7; h=mix(h,(uint64_t)(int64_t)a0); S16f o; memset(&o,0,sizeof o); o.m0=(float)(int32_t)(h>>0); o.m1=(float)(int32_t)(h>>1); o.m2=(float)(int32_t)(h>>2); o.m3=(float)(int32_t)(h>>3); return o; }
S12 c_47(uint8_t a0, int64_t a1, int64_t a2, int16_t a3, S2 a4, S5 a5, uint64_t a6, int32_t a7) { uint64_t h=7; h=mix(h,(uint64_t)a0); h=mix(h,(uint64_t)(int64_t)a1); h=mix(h,(uint64_t)(int64_t)a2); h=mix(h,(uint64_t)(int64_t)a3); h=h_S2(h,a4); h=h_S5(h,a5); h=mix(h,(uint64_t)a6); h=mix(h,(uint64_t)(int64_t)a7); S12 o; memset(&o,0,sizeof o); o.m0=(int32_t)(h>>0); o.m1=(int32_t)(h>>1); o.m2=(float)(int32_t)(h>>2); return o; }
S12 c_48(S5 a0, int64_t a1, S8 a2, float a3, uint8_t a4) { uint64_t h=7; h=h_S5(h,a0); h=mix(h,(uint64_t)(int64_t)a1); h=h_S8(h,a2); h=mix(h,f4(a3)); h=mix(h,(uint64_t)a4); S12 o; memset(&o,0,sizeof o); o.m0=(int32_t)(h>>0); o.m1=(int32_t)(h>>1); o.m2=(float)(int32_t)(h>>2); return o; }
uint64_t c_49(int16_t a0) { uint64_t h=7; h=mix(h,(uint64_t)(int64_t)a0); return h; }
float c_50(uint8_t a0, int32_t a1) { uint64_t h=7; h=mix(h,(uint64_t)a0); h=mix(h,(uint64_t)(int64_t)a1); return (float)(int32_t)h; }
uint8_t c_51(uint64_t a0) { uint64_t h=7; h=mix(h,(uint64_t)a0); return (uint8_t)h; }
S16 c_52(uint64_t a0, S7 a1, S5 a2, _Bool a3, S40 a4, S5 a5) { uint64_t h=7; h=mix(h,(uint64_t)a0); h=h_S7(h,a1); h=h_S5(h,a2); h=mix(h,(uint64_t)a3); h=h_S40(h,a4); h=h_S5(h,a5); S16 o; memset(&o,0,sizeof o); o.m0=(int64_t)(h>>0); o.m1=(double)(int32_t)(h>>1); return o; }
S8 c_53(S8 a0, S1 a1, int32_t a2, S1 a3, S40 a4, S3 a5, S4 a6) { uint64_t h=7; h=h_S8(h,a0); h=h_S1(h,a1); h=mix(h,(uint64_t)(int64_t)a2); h=h_S1(h,a3); h=h_S40(h,a4); h=h_S3(h,a5); h=h_S4(h,a6); S8 o; memset(&o,0,sizeof o); o.m0=(int32_t)(h>>0); o.m1=(float)(int32_t)(h>>1); return o; }
int16_t c_54(uint16_t a0, S7 a1, S16f a2, S16 a3, S16 a4, int16_t a5, _Bool a6, int64_t a7) { uint64_t h=7; h=mix(h,(uint64_t)a0); h=h_S7(h,a1); h=h_S16f(h,a2); h=h_S16(h,a3); h=h_S16(h,a4); h=mix(h,(uint64_t)(int64_t)a5); h=mix(h,(uint64_t)a6); h=mix(h,(uint64_t)(int64_t)a7); return (int16_t)h; }
S8 c_55(int16_t a0, S4 a1, uint16_t a2, S12 a3, uint64_t a4) { uint64_t h=7; h=mix(h,(uint64_t)(int64_t)a0); h=h_S4(h,a1); h=mix(h,(uint64_t)a2); h=h_S12(h,a3); h=mix(h,(uint64_t)a4); S8 o; memset(&o,0,sizeof o); o.m0=(int32_t)(h>>0); o.m1=(float)(int32_t)(h>>1); return o; }
S8 c_56(int16_t a0) { uint64_t h=7; h=mix(h,(uint64_t)(int64_t)a0); S8 o; memset(&o,0,sizeof o); o.m0=(int32_t)(h>>0); o.m1=(float)(int32_t)(h>>1); return o; }
float c_57(int64_t a0, S8 a1, S6 a2, S3 a3) { uint64_t h=7; h=mix(h,(uint64_t)(int64_t)a0); h=h_S8(h,a1); h=h_S6(h,a2); h=h_S3(h,a3); return (float)(int32_t)h; }
S3 c_58(S8d a0, uint16_t a1, int8_t a2) { uint64_t h=7; h=h_S8d(h,a0); h=mix(h,(uint64_t)a1); h=mix(h,(uint64_t)(int64_t)a2); S3 o; memset(&o,0,sizeof o); o.m0=(uint8_t)(h>>0); o.m1=(uint8_t)(h>>1); o.m2=(uint8_t)(h>>2); return o; }
S2 c_59(uint64_t a0, float a1) { uint64_t h=7; h=mix(h,(uint64_t)a0); h=mix(h,f4(a1)); S2 o; memset(&o,0,sizeof o); o.m0=(uint8_t)(h>>0); o.m1=(int8_t)(h>>1); return o; }
uint64_t c_sum(const uint32_t *p, uint64_t n){ uint64_t t=0; for(uint64_t i=0;i<n;i++) t+=p[i]; return t; }
void c_fill(uint32_t *p, uint64_t n, uint32_t v){ for(uint64_t i=0;i<n;i++) p[i]=v+(uint32_t)i; }
int32_t c_edit(S24 *s){ s->m0+=5; s->m1*=2; s->m2=-7; return -1; }
uint64_t c_call(uint64_t (*f)(int8_t,float,S12,double,int16_t,S5,uint64_t)){ S12 a={-3,4,1.5f}; S5 b={1,2,3,4,250}; return f(-5,2.25f,a,-8.5,-300,b,1ull<<63); }
